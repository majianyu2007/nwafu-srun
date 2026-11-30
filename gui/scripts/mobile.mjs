import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { access } from 'node:fs/promises';
import { spawnSync } from 'node:child_process';

const gui = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const [platform, action = 'build', ...extra] = process.argv.slice(2);
if (!['android', 'ios'].includes(platform) || !['init', 'build', 'dev', 'open'].includes(action)) {
  throw new Error('Usage: node scripts/mobile.mjs android|ios [init|build|dev|open] [Tauri arguments...]');
}
if (platform === 'ios' && process.platform !== 'darwin') throw new Error('iOS requires macOS and Xcode');
// Invoke the installed CLI through Node instead of a shell/.cmd shim so argument
// boundaries remain intact on Windows as well as macOS and Linux.
const cli = join(gui, 'node_modules/@tauri-apps/cli/tauri.js');
await access(cli);
function run(args) {
  const result = spawnSync(process.execPath, args, { cwd: gui, stdio: ['ignore', 'inherit', 'inherit'], env: process.env });
  if (result.error) throw result.error;
  if (result.status !== 0) throw new Error(`Command failed (${result.status}): node ${args[0]}`);
}
const generated = join(gui, 'src-tauri/gen', platform === 'ios' ? 'apple/project.yml' : 'android/app/build.gradle.kts');
let initialized = true;
try { await access(generated); } catch { initialized = false; }
if (action === 'init' || !initialized) run([cli, platform, 'init', '--ci']);
run([join(gui, 'scripts/prepare-mobile.mjs'), platform]);
if (action === 'init') process.exit(0);
if (platform === 'ios' && action === 'build') {
  run([cli, 'ios', 'build', '--ci', '--target', 'aarch64', '--no-sign', '--archive-only', ...extra]);
  run([join(gui, 'scripts/package-ios.mjs')]);
} else {
  run([cli, platform, action, ...extra]);
}
