import { copyFile, cp, mkdir, readFile, writeFile } from 'node:fs/promises';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { spawnSync } from 'node:child_process';

const gui = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const tauri = join(gui, 'src-tauri');
const platform = process.argv[2];
if (!['android', 'ios'].includes(platform)) {
  throw new Error('Usage: node scripts/prepare-mobile.mjs android|ios');
}

function replaceRequired(text, pattern, replacement, label) {
  if (!pattern.test(text)) {
    throw new Error(`Unsupported generated ${label}; regenerate with the pinned Tauri CLI`);
  }
  return text.replace(pattern, replacement);
}

function block(text, marker, body, anchor) {
  const start = `<!-- ${marker}:start -->`;
  const end = `<!-- ${marker}:end -->`;
  const value = `${start}\n${body}\n${end}\n`;
  const first = text.indexOf(start);
  if (first >= 0) {
    const last = text.indexOf(end, first);
    if (last < 0) throw new Error(`Unclosed managed block ${marker}`);
    return text.slice(0, first) + value.trimEnd() + text.slice(last + end.length);
  }
  if (!text.includes(anchor)) throw new Error(`Missing native insertion anchor ${anchor}`);
  return text.replace(anchor, value + anchor);
}

function stripBlock(text, marker) {
  const start = `<!-- ${marker}:start -->`;
  const end = `<!-- ${marker}:end -->`;
  const first = text.indexOf(start);
  if (first < 0) return text;
  const last = text.indexOf(end, first);
  if (last < 0) return text;
  const after = text[last + end.length] === '\n' ? last + end.length + 1 : last + end.length;
  return text.slice(0, first) + text.slice(after);
}

async function copy(source, target) {
  await mkdir(dirname(target), { recursive: true });
  await copyFile(source, target);
}

if (platform === 'android') {
  const root = join(tauri, 'gen/android');
  const manifestPath = join(root, 'app/src/main/AndroidManifest.xml');
  let manifest = await readFile(manifestPath, 'utf8');
  const permissions = [
    'INTERNET',
    'ACCESS_NETWORK_STATE',
    'POST_NOTIFICATIONS',
    'FOREGROUND_SERVICE',
    'FOREGROUND_SERVICE_SPECIAL_USE',
  ];
  for (const permission of permissions) {
    const name = `android.permission.${permission}`;
    if (!manifest.includes(`android:name="${name}"`)) {
      manifest = manifest.replace(
        /<application\b/,
        `<uses-permission android:name="${name}" />\n    <application`
      );
    }
  }
  manifest = replaceRequired(
    manifest,
    /<application\b[^>]*>/s,
    (tag) => {
      const cleaned = tag.replace(/\s+android:networkSecurityConfig="[^"]*"/g, '');
      return cleaned.replace(
        />$/,
        '\n        android:networkSecurityConfig="@xml/network_security_config">'
      );
    },
    'Android application'
  );
  manifest = block(
    manifest,
    'srun-services',
    `        <service android:name="cn.nwafu.srun.mobile.SrunForegroundService"
            android:exported="false" android:stopWithTask="false" android:foregroundServiceType="specialUse">
            <property android:name="android.app.PROPERTY_SPECIAL_USE_FGS_SUBTYPE"
                android:value="User-enabled campus network connection monitoring and reauthentication" />
        </service>
        <service android:name="cn.nwafu.srun.mobile.SrunTileService"
            android:exported="true" android:label="校园网" android:icon="@android:drawable/stat_notify_sync"
            android:permission="android.permission.BIND_QUICK_SETTINGS_TILE">
            <intent-filter><action android:name="android.service.quicksettings.action.QS_TILE" /></intent-filter>
            <meta-data android:name="android.service.quicksettings.ACTIVE_TILE" android:value="true" />
        </service>`,
    '</application>'
  );
  // tauri-plugin-deep-link already registers the nwafu-srun scheme in AndroidManifest.xml;
  // strip any legacy duplicate srun-links block so there is a single clean intent filter.
  manifest = stripBlock(manifest, 'srun-links');
  await writeFile(manifestPath, manifest);

  const gradlePath = join(root, 'app/build.gradle.kts');
  let gradle = await readFile(gradlePath, 'utf8');
  gradle = replaceRequired(gradle, /compileSdk\s*=\s*\d+/, 'compileSdk = 36', 'compileSdk');
  gradle = replaceRequired(gradle, /targetSdk\s*=\s*\d+/, 'targetSdk = 36', 'targetSdk');
  gradle = replaceRequired(gradle, /minSdk\s*=\s*\d+/, 'minSdk = 24', 'minSdk');
  const marker = '// srun-signing:start';
  if (!gradle.includes(marker)) {
    gradle += `\n${marker}
val srunKeystore = System.getenv("ANDROID_KEYSTORE_FILE")
if (!srunKeystore.isNullOrBlank()) {
    android.signingConfigs.create("srunRelease") {
        storeFile = file(srunKeystore)
        storePassword = System.getenv("ANDROID_KEYSTORE_PASSWORD")
        keyAlias = System.getenv("ANDROID_KEY_ALIAS")
        keyPassword = System.getenv("ANDROID_KEY_PASSWORD")
    }
    android.buildTypes.getByName("release").signingConfig = android.signingConfigs.getByName("srunRelease")
}
// srun-signing:end
`;
  }
  const packagingMarker = '// srun-packaging:start';
  if (!gradle.includes(packagingMarker)) {
    gradle += `\n${packagingMarker}
android {
    packaging {
        jniLibs {
            useLegacyPackaging = true
        }
    }
}
// srun-packaging:end
`;
  }
  await writeFile(gradlePath, gradle);

  const native = join(tauri, 'mobile/android');
  for (const name of ['SrunPlugin.kt', 'SrunForegroundService.kt', 'SrunTileService.kt']) {
    await copy(join(native, name), join(root, 'app/src/main/java/cn/nwafu/srun/mobile', name));
  }
  await copy(
    join(native, 'network_security_config.xml'),
    join(root, 'app/src/main/res/xml/network_security_config.xml')
  );
  // Sync custom NWAFU Srun adaptive & legacy launcher icons over Tauri template defaults.
  await cp(join(tauri, 'icons/android'), join(root, 'app/src/main/res'), {
    recursive: true,
    force: true,
  });

  const debugPolicy = join(root, 'app/src/debug/res/xml/network_security_config.xml');
  await mkdir(dirname(debugPolicy), { recursive: true });
  await writeFile(
    debugPolicy,
    '<?xml version="1.0" encoding="utf-8"?>\n<network-security-config><base-config cleartextTrafficPermitted="true" /></network-security-config>\n'
  );
  await writeFile(join(root, 'app/srun-mobile.pro'), '-keep class cn.nwafu.srun.mobile.** { *; }\n');
} else {
  if (process.platform !== 'darwin') {
    throw new Error('iOS native preparation requires macOS and XcodeGen');
  }
  const root = join(tauri, 'gen/apple');
  const mainPath = join(root, 'Sources/nwafu-srun-gui/main.mm');
  let main = await readFile(mainPath, 'utf8');
  if (!main.includes('srun_mobile_observe_foreground')) {
    main = replaceRequired(
      main,
      /^(int main\(.*\) \{)$/m,
      'extern "C" void srun_mobile_observe_foreground();\n\n$1\n\tsrun_mobile_observe_foreground();',
      'iOS main function'
    );
    await writeFile(mainPath, main);
  }
  await copy(join(tauri, 'mobile/ios/SrunMobile.swift'), join(root, 'Sources/SrunMobile.swift'));

  // Sync custom NWAFU Srun iOS app icons over Tauri template defaults.
  await cp(
    join(tauri, 'icons/ios'),
    join(root, 'Assets.xcassets/AppIcon.appiconset'),
    { recursive: true, force: true }
  );

  const projectPath = join(root, 'project.yml');
  let project = await readFile(projectPath, 'utf8');
  project = replaceRequired(
    project,
    /(deploymentTarget:\s*\n\s+iOS:)\s*[^\n]+/,
    '$1 "16.0"',
    'iOS deployment target'
  );
  // Exclude compiled static archives in Externals so re-running xcodegen after a build
  // never registers libapp.a as a colliding bundle resource.
  if (!/path:\s*Externals\n\s+excludes:/.test(project)) {
    project = replaceRequired(
      project,
      /^([ \t]*- path: Externals)\n/m,
      '$1\n        excludes: ["**/*.a"]\n',
      'iOS Externals source entry'
    );
  }
  const marker = '        # srun-mobile-info';
  const properties = `${marker}
        NSLocalNetworkUsageDescription: "连接校园网认证服务"
        CFBundleURLTypes:
          - CFBundleURLName: "nwafu-srun"
            CFBundleURLSchemes: ["nwafu-srun"]
        # srun-mobile-info-end
`;
  if (project.includes(marker)) {
    project = project.replace(
      /        # srun-mobile-info\n[\s\S]*?        # srun-mobile-info-end\n/,
      properties
    );
  } else {
    project = replaceRequired(
      project,
      /        LSRequiresIPhoneOS: true\n/,
      (line) => line + properties,
      'iOS Info properties'
    );
  }
  await writeFile(projectPath, project);
  const result = spawnSync('xcodegen', ['generate', '--spec', projectPath], {
    cwd: root,
    stdio: ['ignore', 'inherit', 'inherit'],
  });
  if (result.error) throw result.error;
  if (result.status !== 0) throw new Error(`XcodeGen exited ${result.status}`);
}
console.log(`Prepared ${platform} native integration`);
