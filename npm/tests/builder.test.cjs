'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { createHash } = require('node:crypto');
const { spawnSync } = require('node:child_process');
const { gunzipSync } = require('node:zlib');
const repo = path.resolve(__dirname, '..', '..');
const script = path.join(repo, 'npm', 'build-platform-package.mjs');
const manifest = JSON.parse(fs.readFileSync(path.join(repo, 'npm', 'boring-moke-cli', 'package.json'), 'utf8'));
// This variable only selects a local artifact for these tests. The runtime loader
// has no environment-based binary override and never executes this test setting.
const nativeBinary = process.env.BMCLI_TEST_NATIVE_BINARY || path.join(repo, 'target', 'release', 'bmcli.exe');
const available = fs.existsSync(nativeBinary);
function temporary(t) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'bmcli-npm-build-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  return dir;
}
function build(output, target = 'x86_64-pc-windows-msvc', extras = [], selectedBinary = nativeBinary) {
  return spawnSync(process.execPath, [script, '--target', target, '--binary', selectedBinary, '--output-dir', output, ...extras],
    { cwd: repo, encoding: 'utf8', windowsHide: true, timeout: 10000 });
}

test('platform builder packages a real Windows x64 release artifact with exact version, licenses and checksum', { skip: !available }, t => {
  const output = temporary(t); const result = build(output);
  assert.equal(result.status, 0, result.stderr);
  const summary = JSON.parse(result.stdout);
  const directory = path.join(output, 'boring-moke-cli-win32-x64');
  assert.equal(summary.directory, directory);
  const pkg = JSON.parse(fs.readFileSync(path.join(directory, 'package.json'), 'utf8'));
  assert.equal(pkg.name, 'boring-moke-cli-win32-x64'); assert.equal(pkg.version, manifest.version);
  assert.equal(pkg.license, 'MIT OR Apache-2.0');
  assert.deepEqual(pkg.os, ['win32']); assert.deepEqual(pkg.cpu, ['x64']);
  assert.equal(pkg.bmcli.target, 'x86_64-pc-windows-msvc');
  assert.equal(pkg.scripts, undefined);
  const bytes = fs.readFileSync(path.join(directory, 'bin', 'bmcli.exe'));
  assert.deepEqual(bytes, fs.readFileSync(nativeBinary));
  const digest = createHash('sha256').update(bytes).digest('hex');
  assert.equal(pkg.bmcli.sha256, digest); assert.equal(summary.binary_sha256, digest);
  for (const license of ['LICENSE-MIT', 'LICENSE-APACHE']) assert.equal(fs.readFileSync(path.join(directory, license), 'utf8'), fs.readFileSync(path.join(repo, license), 'utf8'));
});

test('platform builder rejects relabeling a real Windows artifact as a Linux ELF executable', { skip: !available }, t => {
  const output = temporary(t); const result = build(output, 'x86_64-unknown-linux-gnu');
  assert.equal(result.status, 1);
  assert.match(result.stderr, /ELF/);
  assert.deepEqual(fs.readdirSync(output), []);
});

test('platform builder rejects a matching-architecture executable whose version is not the CLI release', {skip: process.platform !== 'win32' || process.arch !== 'x64'}, t => {
  const output=temporary(t);
  const result=build(output,'x86_64-pc-windows-msvc',[],process.execPath);
  assert.equal(result.status,1);
  assert.match(result.stderr,/version does not match/);
  assert.deepEqual(fs.readdirSync(output),[]);
});

test('platform builder refuses to overwrite a completed platform package', { skip: !available }, t => {
  const output = temporary(t); const first = build(output); assert.equal(first.status, 0, first.stderr);
  const file = path.join(output, 'boring-moke-cli-win32-x64', 'package.json');
  const original = fs.readFileSync(file, 'utf8');
  const second = build(output); assert.equal(second.status, 1); assert.match(second.stderr, /already exists/);
  assert.equal(fs.readFileSync(file, 'utf8'), original);
});

test('platform builder rejects unsupported targets and repeated arguments before generating any files', { skip: !available }, t => {
  const output = temporary(t);
  const unsupported = build(output, 'aarch64-unknown-linux-musl'); assert.equal(unsupported.status, 1);
  const repeated = build(output, 'x86_64-pc-windows-msvc', ['--target', 'x86_64-pc-windows-msvc']); assert.equal(repeated.status, 1);
  assert.deepEqual(fs.readdirSync(output), []);
});

const npmCli = [
  process.env.npm_execpath,
  path.join(path.dirname(process.execPath), 'node_modules', 'npm', 'bin', 'npm-cli.js'),
  path.join(path.dirname(process.execPath), '..', 'lib', 'node_modules', 'npm', 'bin', 'npm-cli.js'),
].find(candidate => candidate && candidate.endsWith('.js') && fs.existsSync(candidate));

function assertNoPackagedDotenv(packageRoot, fixtureRoot) {
  const dummySecret = 'PACKAGING_DUMMY_SECRET_NEVER_PUBLISH_7c41';
  for (const relative of ['.env', '.env.production', 'bin/.env', 'lib/.env', 'lib/.env.local']) {
    const file = path.join(packageRoot, relative);
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, `BMCLI_API_KEY=${dummySecret}\n`);
  }
  const emptyConfig = path.join(fixtureRoot, 'empty-npmrc'); fs.writeFileSync(emptyConfig, '');
  const result = spawnSync(process.execPath, [npmCli, 'pack', '--offline', '--ignore-scripts', '--json', '--cache', path.join(fixtureRoot, 'npm-cache'), '--userconfig', emptyConfig],
    { cwd: packageRoot, encoding: 'utf8', windowsHide: true, timeout: 20000 });
  assert.equal(result.status, 0, result.stderr);
  const packed = JSON.parse(result.stdout)[0];
  for (const file of packed.files) {
    const basename = path.posix.basename(file.path);
    assert.ok(basename !== '.env' && !basename.startsWith('.env.'), `secret dotenv file was packaged: ${file.path}`);
  }
  const tar = gunzipSync(fs.readFileSync(path.join(packageRoot, packed.filename)));
  assert.equal(tar.includes(Buffer.from(dummySecret)), false, 'a dummy API key leaked into the npm archive');
}

test('npm main package excludes root and nested dotenv files and dummy credentials from its real offline tarball', { skip: !npmCli }, t => {
  const fixtureRoot = temporary(t), packageRoot = path.join(fixtureRoot, 'main-package');
  fs.cpSync(path.join(repo, 'npm', 'boring-moke-cli'), packageRoot, { recursive: true,
    filter: source => path.basename(source) !== 'node_modules' && path.basename(source) !== '.env' && !path.basename(source).startsWith('.env.') });
  assertNoPackagedDotenv(packageRoot, fixtureRoot);
});

test('npm native platform package excludes injected dotenv files and dummy credentials from its real offline tarball', { skip: !npmCli || !available }, t => {
  const fixtureRoot = temporary(t), output = path.join(fixtureRoot, 'platforms');
  const result = build(output); assert.equal(result.status, 0, result.stderr);
  assertNoPackagedDotenv(JSON.parse(result.stdout).directory, fixtureRoot);
});
