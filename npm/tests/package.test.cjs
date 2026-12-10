'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const root = path.resolve(__dirname, '..', 'boring-moke-cli');
const manifest = JSON.parse(fs.readFileSync(path.join(root, 'package.json'), 'utf8'));

test('main npm package exposes both command names through the same checked-in launcher', () => {
  assert.equal(manifest.name, 'boring-moke-cli');
  assert.deepEqual(Object.keys(manifest.bin).sort(), ['bmcli', 'boring-moke-cli']);
  assert.equal(manifest.bin.bmcli, manifest.bin['boring-moke-cli']);
  assert.equal(manifest.bin.bmcli.replaceAll('\\', '/'), 'bin/bmcli.cjs');
  const launcher = fs.readFileSync(path.join(root, manifest.bin.bmcli), 'utf8');
  assert.ok(launcher.startsWith('#!/usr/bin/env node'));
});

test('platform packages are optional dependencies pinned to the exact main package version', () => {
  assert.deepEqual(Object.keys(manifest.optionalDependencies).sort(), [
    'boring-moke-cli-darwin-arm64', 'boring-moke-cli-darwin-x64',
    'boring-moke-cli-linux-x64-gnu', 'boring-moke-cli-win32-x64',
  ]);
  for (const version of Object.values(manifest.optionalDependencies)) assert.equal(version, manifest.version);
  assert.match(manifest.version, /^\d+\.\d+\.\d+(?:-[A-Za-z0-9.-]+)?$/);
  assert.equal(manifest.engines.node, '>=22');
});

test('the published wrapper carries both licenses and has no install-time downloads or native builds', () => {
  assert.equal(manifest.license, 'MIT OR Apache-2.0');
  for (const name of ['LICENSE-MIT', 'LICENSE-APACHE']) assert.ok(fs.readFileSync(path.join(root, name), 'utf8').trim().length > 100);
  for (const hook of ['preinstall', 'install', 'postinstall']) assert.equal(manifest.scripts?.[hook], undefined);
  const runtime = fs.readFileSync(path.join(root, 'lib', 'platform.cjs'), 'utf8') + fs.readFileSync(path.join(root, 'bin', 'bmcli.cjs'), 'utf8');
  assert.doesNotMatch(runtime, /\brequire\(['"](?:https?|node:https?)['"]\)|\bfetch\s*\(|\bcargo\b/);
});
