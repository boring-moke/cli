#!/usr/bin/env node
import { readFile, writeFile, mkdir, stat, copyFile } from 'node:fs/promises';
import { resolve, join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createHash } from 'node:crypto';
import { execFileSync } from 'node:child_process';

const root = fileURLToPath(new URL('..', import.meta.url));
const targets = {
  'x86_64-pc-windows-msvc': { suffix: 'win32-x64', os: 'win32', cpu: 'x64', executable: 'bmcli.exe' },
  'x86_64-unknown-linux-gnu': { suffix: 'linux-x64-gnu', os: 'linux', cpu: 'x64', libc: ['glibc'], executable: 'bmcli' },
  'aarch64-apple-darwin': { suffix: 'darwin-arm64', os: 'darwin', cpu: 'arm64', executable: 'bmcli' },
  'x86_64-apple-darwin': { suffix: 'darwin-x64', os: 'darwin', cpu: 'x64', executable: 'bmcli' },
};

function validateBinary(bytes, target) {
  if (bytes.length < 1024) throw new Error('Input is too small to be a release binary.');
  if (target === 'x86_64-pc-windows-msvc') {
    if (bytes.toString('ascii', 0, 2) !== 'MZ') throw new Error('Expected a Windows PE binary.');
    const offset = bytes.readUInt32LE(0x3c);
    if (offset + 6 > bytes.length || bytes.readUInt32LE(offset) !== 0x00004550 || bytes.readUInt16LE(offset + 4) !== 0x8664) throw new Error('Expected an x64 Windows binary.');
  } else if (target === 'x86_64-unknown-linux-gnu') {
    if (!bytes.subarray(0, 4).equals(Buffer.from([0x7f, 69, 76, 70])) || bytes[4] !== 2 || bytes[5] !== 1 || bytes.readUInt16LE(18) !== 62) throw new Error('Expected an x64 ELF binary.');
  } else {
    const cpu = target.startsWith('aarch64') ? 0x0100000c : 0x01000007;
    if (bytes.readUInt32LE(0) !== 0xfeedfacf || bytes.readUInt32LE(4) !== cpu) throw new Error('Expected a matching 64-bit Mach-O binary.');
  }
}

async function main() {
  const values = {};
  for (let i = 2; i < process.argv.length; i += 2) {
    const flag = process.argv[i];
    if (!['--target', '--binary', '--output-dir'].includes(flag) || values[flag] !== undefined || !process.argv[i + 1]) throw new Error('Usage: node npm/build-platform-package.mjs --target TARGET --binary FILE --output-dir DIR');
    values[flag] = process.argv[i + 1];
  }
  const target = values['--target'], metadata = targets[target];
  if (!metadata || !values['--binary'] || !values['--output-dir']) throw new Error('Provide a supported target, --binary and --output-dir.');
  const manifest = JSON.parse(await readFile(join(root, 'npm', 'boring-moke-cli', 'package.json'), 'utf8'));
  const cargo = await readFile(join(root, 'Cargo.toml'), 'utf8');
  const version = /^version\s*=\s*"([^"]+)"/m.exec(cargo)?.[1];
  if (manifest.version !== version) throw new Error('Cargo and npm versions differ.');
  const binary = resolve(values['--binary']);
  if (!(await stat(binary)).isFile()) throw new Error('The input binary is not a regular file.');
  const bytes = await readFile(binary); validateBinary(bytes, target);
  if (process.platform === metadata.os && process.arch === metadata.cpu) {
    const actual = execFileSync(binary, ['--version'], { encoding: 'utf8', windowsHide: true, timeout: 10000 }).trim();
    if (actual !== `bmcli ${version}`) throw new Error('The native executable version does not match Cargo and npm. Build a fresh release binary.');
  }
  const name = 'boring-moke-cli-' + metadata.suffix;
  const output = resolve(values['--output-dir'], name);
  try { await stat(output); throw new Error('Output already exists; choose a fresh output directory.'); } catch (error) { if (error.code !== 'ENOENT') throw error; }
  await mkdir(join(output, 'bin'), { recursive: true });
  const executable = join('bin', metadata.executable).replaceAll('\\', '/');
  await writeFile(join(output, executable), bytes, { mode: 0o755 });
  await writeFile(join(output, 'package.json'), JSON.stringify({
    name, version, description: `BoringMokeCli native executable for ${target}`,
    license: 'MIT OR Apache-2.0', os: [metadata.os], cpu: [metadata.cpu],
    repository: { type: 'git', url: 'git+https://github.com/boring-moke/cli.git' },
    homepage: 'https://github.com/boring-moke/cli',
    ...(metadata.libc ? { libc: metadata.libc } : {}),
    files: [executable, 'LICENSE-MIT', 'LICENSE-APACHE', 'README.md'],
    publishConfig: { access: 'public', registry: 'https://registry.npmjs.org/' },
    bmcli: { target, executable, sha256: createHash('sha256').update(bytes).digest('hex') },
  }, null, 2) + '\n');
  for (const license of ['LICENSE-MIT', 'LICENSE-APACHE']) await copyFile(join(root, license), join(output, license));
  await writeFile(join(output, 'README.md'), `# ${name}\n\nNative ${target} executable for BoringMokeCli ${version}.\n\nInstall the main package \`boring-moke-cli\` to obtain the \`bmcli\` and \`boring-moke-cli\` commands. This package is selected by platform; it contains no installer scripts.\n\nLicensed under MIT OR Apache-2.0.\n`);
  process.stdout.write(JSON.stringify({ name, version, target, directory: output, binary_sha256: createHash('sha256').update(bytes).digest('hex') }) + '\n');
}
main().catch(error => { process.stderr.write(`Platform package failed: ${error.message}\n`); process.exitCode = 1; });
