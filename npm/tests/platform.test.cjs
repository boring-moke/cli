'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const mainRoot = path.resolve(__dirname, '..', 'boring-moke-cli');
const { selectPlatform, resolveBinary } = require(path.join(mainRoot, 'lib', 'platform.cjs'));
const manifest = JSON.parse(fs.readFileSync(path.join(mainRoot, 'package.json'), 'utf8'));
const glibc = { header: { glibcVersionRuntime: '2.35' } };

function temporary(t) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'bmcli-npm-unit-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  return dir;
}
function fixture(t, options = {}) {
  const dir = temporary(t);
  const selected = selectPlatform('win32', 'x64');
  const packageFile = path.join(dir, 'package.json');
  fs.writeFileSync(packageFile, JSON.stringify({ name: selected.packageName, version: options.version || manifest.version }));
  const binary = path.join(dir, selected.binaryRelative);
  if (options.binary !== false) {
    fs.mkdirSync(path.dirname(binary), { recursive: true });
    fs.writeFileSync(binary, 'OFFLINE_LOADER_FILE_FIXTURE', { mode: 0o755 });
  }
  return { dir, selected, packageFile, binary, options: { platform: 'win32', arch: 'x64', resolvePackage: specifier => {
    assert.equal(specifier, `${selected.packageName}/package.json`);
    return packageFile;
  } } };
}

test('four supported platform selections map to the intended packages and Rust targets', () => {
  for (const [platform, arch, report, packageSuffix, target, extension] of [
    ['win32', 'x64', undefined, 'win32-x64', 'x86_64-pc-windows-msvc', '.exe'],
    ['linux', 'x64', glibc, 'linux-x64-gnu', 'x86_64-unknown-linux-gnu', ''],
    ['darwin', 'arm64', undefined, 'darwin-arm64', 'aarch64-apple-darwin', ''],
    ['darwin', 'x64', undefined, 'darwin-x64', 'x86_64-apple-darwin', ''],
  ]) {
    const selected = selectPlatform(platform, arch, report);
    assert.deepEqual(Object.keys(selected).sort(), ['binaryRelative', 'packageName', 'target']);
    assert.equal(selected.packageName, `boring-moke-cli-${packageSuffix}`);
    assert.equal(selected.target, target);
    assert.equal(path.basename(selected.binaryRelative), `bmcli${extension}`);
    assert.equal(path.isAbsolute(selected.binaryRelative), false);
  }
});

test('unsupported operating systems and architectures fail before resolving a package', () => {
  for (const [platform, arch] of [['win32', 'arm64'], ['linux', 'arm64'], ['darwin', 'ppc64'], ['freebsd', 'x64'], ['aix', 'ppc64'], ['sunos', 'x64']]) {
    assert.throws(() => selectPlatform(platform, arch, glibc), { code: 'UNSUPPORTED_PLATFORM' });
  }
});

test('Linux musl and unknown libc are explicitly rejected; GNU requires report evidence', () => {
  for (const report of [undefined, null, {}, { header: {} }, { header: { glibcVersionRuntime: '' } }, { header: { glibcVersionRuntime: 2.35 } }]) {
    assert.throws(() => selectPlatform('linux', 'x64', report), { code: 'UNSUPPORTED_LIBC' });
  }
  assert.equal(selectPlatform('linux', 'x64', glibc).packageName, 'boring-moke-cli-linux-x64-gnu');
});

test('binary resolution uses the selected installed package and returns an absolute file path', t => {
  const f = fixture(t);
  assert.equal(resolveBinary(f.options), f.binary);
  assert.equal(path.isAbsolute(resolveBinary(f.options)), true);
});

test('missing optional platform package reports an actionable distinct error', () => {
  assert.throws(() => resolveBinary({ platform: 'win32', arch: 'x64', resolvePackage: () => {
    throw Object.assign(new Error('not installed'), { code: 'MODULE_NOT_FOUND' });
  } }), error => error.code === 'PLATFORM_PACKAGE_MISSING' && /boring-moke-cli-win32-x64/.test(error.message));
});

test('an installed platform package with a different version is rejected', t => {
  const f = fixture(t, { version: '0.0.0-test-incompatible' });
  assert.throws(() => resolveBinary(f.options), { code: 'PLATFORM_VERSION_MISMATCH' });
});

test('invalid package metadata is rejected without running any binary', t => {
  const f = fixture(t);
  for (const value of ['{', 'null', '[]']) {
    fs.writeFileSync(f.packageFile, value);
    assert.throws(() => resolveBinary(f.options), { code: 'PLATFORM_PACKAGE_INVALID' });
  }
});

test('a missing native binary or a directory masquerading as that binary is rejected', t => {
  const f = fixture(t, { binary: false });
  assert.throws(() => resolveBinary(f.options), { code: 'BINARY_NOT_FOUND' });
  fs.mkdirSync(f.binary, { recursive: true });
  assert.throws(() => resolveBinary(f.options), { code: 'BINARY_NOT_FOUND' });
});

test('POSIX non-executable files are rejected on a POSIX test host', { skip: process.platform === 'win32' }, t => {
  const dir = temporary(t);
  const selected = selectPlatform('linux', 'x64', glibc);
  const packageFile = path.join(dir, 'package.json');
  fs.writeFileSync(packageFile, JSON.stringify({ name: selected.packageName, version: manifest.version }));
  const binary = path.join(dir, selected.binaryRelative);
  fs.mkdirSync(path.dirname(binary), { recursive: true }); fs.writeFileSync(binary, 'fixture', { mode: 0o600 });
  assert.throws(() => resolveBinary({ platform: 'linux', arch: 'x64', report: glibc, resolvePackage: () => packageFile }), { code: 'BINARY_NOT_EXECUTABLE' });
});
