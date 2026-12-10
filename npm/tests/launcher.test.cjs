'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawnSync } = require('node:child_process');
const mainRoot = path.resolve(__dirname, '..', 'boring-moke-cli');
const { selectPlatform } = require(path.join(mainRoot, 'lib', 'platform.cjs'));
const metadata = JSON.parse(fs.readFileSync(path.join(mainRoot, 'package.json'), 'utf8'));

function packageCopy(t) {
  const temp = fs.mkdtempSync(path.join(os.tmpdir(), 'bmcli-npm-launcher-'));
  t.after(() => fs.rmSync(temp, { recursive: true, force: true }));
  const root = path.join(temp, 'wrapper');
  for (const relative of ['package.json', 'bin/bmcli.cjs', 'lib/platform.cjs']) {
    fs.mkdirSync(path.dirname(path.join(root, relative)), { recursive: true });
    fs.copyFileSync(path.join(mainRoot, relative), path.join(root, relative));
  }
  const report = process.report?.getReport();
  const selected = selectPlatform(process.platform, process.arch, report);
  fs.writeFileSync(path.join(temp, '.env'), 'BMCLI_BASE_URL=https://api.example.test\nBMCLI_API_KEY=\nBMCLI_IMAGE_MODEL=gpt-image-2-c\nBMCLI_DATA_DIR=data\n');
  const env = { ...process.env, NODE_PATH: '' };
  return { temp, root, selected, env };
}

test('launcher forwards exact argv boundaries and returns the native child exit code', t => {
  const f = packageCopy(t);
  const platformRoot = path.join(f.root, 'node_modules', f.selected.packageName);
  const binary = path.join(platformRoot, f.selected.binaryRelative);
  fs.mkdirSync(path.dirname(binary), { recursive: true });
  fs.writeFileSync(path.join(platformRoot, 'package.json'), JSON.stringify({ name: f.selected.packageName, version: metadata.version }));
  // A local copy of the running Node executable acts as an instrumented child.
  // This verifies process forwarding on the current host, without calling media APIs.
  fs.copyFileSync(process.execPath, binary); fs.chmodSync(binary, 0o755);
  const forwarded = ['image-generator', '--prompt', 'words with spaces', '中文', 'quote"value', "single'quote", '--json'];
  const script = 'process.stdout.write(JSON.stringify(process.argv.slice(1)));process.exit(37)';
  const result = spawnSync(process.execPath, [path.join(f.root, 'bin', 'bmcli.cjs'), '--eval', script, '--', ...forwarded],
    { cwd: f.temp, env: f.env, encoding: 'utf8', windowsHide: true, timeout: 10000 });
  assert.equal(result.error, undefined);
  assert.equal(result.status, 37, result.stderr);
  assert.deepEqual(JSON.parse(result.stdout), forwarded);
});

test('launcher with no installed platform package fails actionably instead of downloading anything', t => {
  const f = packageCopy(t);
  const result = spawnSync(process.execPath, [path.join(f.root, 'bin', 'bmcli.cjs'), '--help'],
    { cwd: f.temp, env: f.env, encoding: 'utf8', windowsHide: true, timeout: 10000 });
  assert.equal(result.error, undefined);
  assert.equal(result.status, 1);
  assert.equal(result.stdout, '');
  assert.ok(result.stderr.includes(f.selected.packageName), result.stderr);
  assert.equal(fs.existsSync(path.join(f.root, 'node_modules')), false);
});
