import { cp, mkdir, mkdtemp, readdir, rm, stat, writeFile } from 'node:fs/promises';
import { createReadStream } from 'node:fs';
import { createHash } from 'node:crypto';
import { basename, dirname, join, resolve } from 'node:path';
import { tmpdir } from 'node:os';
import { fileURLToPath } from 'node:url';
import { spawnSync } from 'node:child_process';

const gui = resolve(dirname(fileURLToPath(import.meta.url)), '..');
if (process.platform !== 'darwin') throw new Error('Unsigned IPA packaging requires macOS');
const explicitArchive = process.argv[2];

async function archivesIn(directory) {
  const entries = await readdir(directory, { withFileTypes: true });
  const archives = [];
  for (const entry of entries) {
    if (!entry.isDirectory()) continue;
    const path = join(directory, entry.name);
    if (entry.name.endsWith('.xcarchive')) archives.push(path);
    else if (!['.git', 'DerivedData'].includes(entry.name)) {
      archives.push(...(await archivesIn(path)));
    }
  }
  return archives;
}

const candidates = explicitArchive
  ? [resolve(explicitArchive)]
  : await archivesIn(join(gui, 'src-tauri/gen/apple'));
if (candidates.length === 0) {
  throw new Error('No iOS archive found; run tauri ios build --no-sign --archive-only first');
}
const dated = await Promise.all(
  candidates.map(async (path) => ({ path, time: (await stat(path)).mtimeMs }))
);
dated.sort((a, b) => b.time - a.time);
const archive = dated[0].path;
const applications = join(archive, 'Products/Applications');
const apps = (await readdir(applications, { withFileTypes: true })).filter(
  (entry) => entry.isDirectory() && entry.name.endsWith('.app')
);
if (apps.length !== 1) {
  throw new Error(`Expected one application in ${applications}, got ${apps.length}`);
}
const appPath = join(applications, apps[0].name);
const platform = spawnSync(
  '/usr/bin/plutil',
  ['-extract', 'CFBundleSupportedPlatforms.0', 'raw', '-o', '-', join(appPath, 'Info.plist')],
  { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }
);
if (platform.error) throw platform.error;
if (platform.status !== 0 || platform.stdout.trim() !== 'iPhoneOS') {
  throw new Error('The archive is not an iOS device application');
}
const signature = spawnSync('/usr/bin/codesign', ['--verify', appPath], {
  encoding: 'utf8',
  stdio: ['ignore', 'pipe', 'pipe'],
});
if (signature.error) throw signature.error;
if (signature.status === 0) {
  throw new Error('Archive is signed; refusing to label a signed app as unsigned');
}
if (!signature.stderr.includes('not signed at all')) {
  throw new Error(`Cannot verify unsigned archive: ${signature.stderr.trim()}`);
}

const staging = await mkdtemp(join(tmpdir(), 'nwafu-srun-ipa-'));
const ipaName = 'nwafu-srun-gui-ios-arm64-unsigned.ipa';
const output = join(gui, 'artifacts', ipaName);
try {
  const payload = join(staging, 'Payload');
  await mkdir(payload);
  await cp(appPath, join(payload, basename(appPath)), {
    recursive: true,
    preserveTimestamps: true,
  });
  await mkdir(dirname(output), { recursive: true });
  await rm(output, { force: true });
  // --norsrc --noextattr strips macOS AppleDouble `._*` resource forks that break iOS re-signers.
  const result = spawnSync(
    '/usr/bin/ditto',
    ['-c', '-k', '--norsrc', '--noextattr', '--keepParent', 'Payload', output],
    {
      cwd: staging,
      stdio: ['ignore', 'inherit', 'inherit'],
      env: { ...process.env, COPYFILE_DISABLE: '1' },
    }
  );
  if (result.error) throw result.error;
  if (result.status !== 0) throw new Error(`IPA packaging failed (${result.status})`);

  const hash = createHash('sha256');
  for await (const chunk of createReadStream(output)) hash.update(chunk);
  await writeFile(
    join(gui, 'artifacts', 'nwafu-srun-gui-ios-arm64-unsigned.sha256'),
    `${hash.digest('hex')}  ${ipaName}\n`
  );
  console.log(output);
  console.log('Unsigned IPA: sign with your own Apple identity before installing on a device.');
} finally {
  await rm(staging, { recursive: true, force: true });
}
