import { appendFile, chmod, mkdtemp, writeFile } from 'node:fs/promises';
import { randomBytes } from 'node:crypto';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { spawnSync } from 'node:child_process';

if (!process.env.GITHUB_ENV) throw new Error('CI helper only; local builds should supply ANDROID_KEYSTORE_* environment variables');
const folder = await mkdtemp(join(tmpdir(), 'nwafu-srun-signing-'));
await chmod(folder, 0o700);
const keystore = join(folder, 'release.jks');
const supplied = Boolean(process.env.ANDROID_KEYSTORE_BASE64);
const password = supplied ? process.env.ANDROID_KEYSTORE_PASSWORD : randomBytes(32).toString('hex');
const alias = supplied ? process.env.ANDROID_KEY_ALIAS : 'nwafu-srun-ci';
const keyPassword = supplied ? (process.env.ANDROID_KEY_PASSWORD || password) : password;
if (!password || !alias || !keyPassword) throw new Error('Signing secrets require ANDROID_KEYSTORE_PASSWORD and ANDROID_KEY_ALIAS');
for (const value of [password, alias, keyPassword]) {
  if (/[\r\n]/.test(value)) throw new Error('Signing environment values cannot contain newlines');
}
if (supplied) {
  await writeFile(keystore, Buffer.from(process.env.ANDROID_KEYSTORE_BASE64, 'base64'), { mode: 0o600 });
} else {
  console.log(`::add-mask::${password}`);
  const result = spawnSync('keytool', ['-genkeypair', '-noprompt', '-keystore', keystore,
    '-storetype', 'JKS', '-storepass:env', 'SRUN_STORE_PASSWORD', '-keypass:env', 'SRUN_KEY_PASSWORD',
    '-alias', alias, '-keyalg', 'RSA', '-keysize', '3072', '-validity', '10000',
    '-dname', 'CN=NWAFU Srun CI,OU=Ephemeral artifact signing'], {
    env: { ...process.env, SRUN_STORE_PASSWORD: password, SRUN_KEY_PASSWORD: keyPassword },
    stdio: ['ignore', 'inherit', 'inherit'],
  });
  if (result.error) throw result.error;
  if (result.status !== 0) throw new Error(`keytool exited ${result.status}`);
  await chmod(keystore, 0o600);
}
const values = {
  ANDROID_KEYSTORE_FILE: keystore,
  ANDROID_KEYSTORE_PASSWORD: password,
  ANDROID_KEY_ALIAS: alias,
  ANDROID_KEY_PASSWORD: keyPassword,
  ANDROID_SIGNING_KIND: supplied ? 'release-key' : 'ephemeral-key',
};
await appendFile(process.env.GITHUB_ENV, Object.entries(values).map(([key, value]) => `${key}=${value}\n`).join(''));
if (process.env.GITHUB_STEP_SUMMARY) {
  await appendFile(process.env.GITHUB_STEP_SUMMARY, supplied
    ? 'Android APK signed with the configured release identity.\n'
    : 'Android APK uses a per-job ephemeral signing key. It is installable, but cannot update APKs from other jobs/runs. Configure the ANDROID_KEYSTORE_BASE64, ANDROID_KEYSTORE_PASSWORD, ANDROID_KEY_ALIAS and optional ANDROID_KEY_PASSWORD secrets for a stable identity.\n');
}
