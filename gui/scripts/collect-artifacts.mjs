import { copyFile, mkdir, readFile, readdir, writeFile } from 'node:fs/promises';
import { createReadStream } from 'node:fs';
import { createHash } from 'node:crypto';
import { basename, dirname, extname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { spawnSync } from 'node:child_process';

const gui = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const [platform, architecture, target] = process.argv.slice(2);
if (
  !['macos', 'windows', 'linux', 'android'].includes(platform) ||
  !architecture ||
  (platform !== 'android' && !target)
) {
  throw new Error(
    'Usage: node scripts/collect-artifacts.mjs macos|windows|linux|android ARCH [RUST_TARGET]'
  );
}
const output = join(gui, 'artifacts');
await mkdir(output, { recursive: true });

async function walk(directory) {
  const files = [];
  for (const entry of await readdir(directory, { withFileTypes: true })) {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) {
      if (entry.name.endsWith('.app')) {
        files.push(path);
      } else if (!entry.name.endsWith('.AppDir') && entry.name !== 'squashfs-root') {
        files.push(...(await walk(path)));
      }
    } else {
      files.push(path);
    }
  }
  return files;
}

const published = [];
const root =
  platform === 'android'
    ? join(gui, 'src-tauri/gen/android/app/build/outputs/apk')
    : join(gui, 'target', target, 'release/bundle');
const files = await walk(root);
const signingSuffix =
  platform === 'android' && process.env.ANDROID_SIGNING_KIND === 'ephemeral-key'
    ? '-ephemeral'
    : '';
// Distinct `nwafu-srun-gui-` prefix guarantees zero filename collision with Go CLI binaries in GitHub Releases.
const prefix = `nwafu-srun-gui-${platform}-${architecture}${signingSuffix}`;

if (platform === 'android') {
  const abiDirMap = {
    'arm64-v8a': 'arm64',
    'armeabi-v7a': 'arm',
    x86_64: 'x86_64',
    universal: 'universal',
  };
  const flavorDir = abiDirMap[architecture];
  const metadataFiles = files.filter((file) => {
    if (basename(file) !== 'output-metadata.json') return false;
    if (!/[/\\]release[/\\]/i.test(file)) return false;
    if (flavorDir && !new RegExp(`[/\\\\]${flavorDir}[/\\\\]release[/\\\\]`, 'i').test(file)) {
      return false;
    }
    return true;
  });
  const apks = [];
  for (const metadataFile of metadataFiles) {
    const metadata = JSON.parse(await readFile(metadataFile, 'utf8'));
    for (const element of metadata.elements ?? []) {
      if (element.outputFile.endsWith('-unsigned.apk')) {
        throw new Error('Android release APK is unsigned; configure Android signing first');
      }
      apks.push(join(dirname(metadataFile), element.outputFile));
    }
  }
  if (apks.length !== 1) {
    throw new Error(`Expected one release APK for ${architecture}, got ${apks.length}`);
  }
  const name = `${prefix}.apk`;
  await copyFile(apks[0], join(output, name));
  published.push(name);
} else {
  const extensions =
    platform === 'macos'
      ? ['.dmg', '.app']
      : platform === 'windows'
        ? ['.msi', '.exe']
        : ['.deb', '.rpm', '.AppImage'];
  for (const extension of extensions) {
    const matches = files.filter((file) => {
      if (extname(file) !== extension) return false;
      const name = basename(file);
      // Ignore temporary read-write disk images left behind by interrupted macOS bundle_dmg.sh runs.
      if (extension === '.dmg' && name.startsWith('rw.')) return false;
      // Ignore Tauri's downloaded linuxdeploy/appimagetool helper AppImages cached under bundle/appimage.
      if (extension === '.AppImage' && /^(linuxdeploy|appimagetool)/i.test(name)) return false;
      return true;
    });
    if (matches.length !== 1) {
      throw new Error(
        `Expected one ${extension} artifact, got ${matches.length}: ${matches.join(', ')}`
      );
    }
    const suffix =
      extension === '.app'
        ? '.app.tar.gz'
        : extension === '.exe'
          ? '-setup.exe'
          : extension;
    const name = `${prefix}${suffix}`;
    if (extension === '.app') {
      const result = spawnSync(
        'tar',
        ['-czf', join(output, name), '-C', dirname(matches[0]), basename(matches[0])],
        {
          stdio: ['ignore', 'inherit', 'inherit'],
          env: { ...process.env, COPYFILE_DISABLE: '1' },
        }
      );
      if (result.error) throw result.error;
      if (result.status !== 0) throw new Error(`Application archive failed (${result.status})`);
    } else {
      await copyFile(matches[0], join(output, name));
    }
    published.push(name);
  }
}

const sums = [];
for (const name of published) {
  const hash = createHash('sha256');
  for await (const chunk of createReadStream(join(output, name))) hash.update(chunk);
  sums.push(`${hash.digest('hex')}  ${name}`);
}
await writeFile(join(output, `${prefix}.sha256`), `${sums.join('\n')}\n`);
console.log(published.join('\n'));
