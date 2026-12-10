'use strict';

const fs = require('node:fs');
const path = require('node:path');
const rootPackage = require('../package.json');

function failure(code, message) {
  const error = new Error(message);
  error.code = code;
  return error;
}

function reinstallHint() {
  return `Reinstall with: npm install -g boring-moke-cli@${rootPackage.version} --include=optional. For a local installation, omit -g.`;
}

/** Select a published native package; report is process.report.getReport()'s object. */
function selectPlatform(platform, arch, report) {
  if (platform === 'win32' && arch === 'x64') {
    return {
      packageName: 'boring-moke-cli-win32-x64',
      binaryRelative: 'bin/bmcli.exe',
      target: 'x86_64-pc-windows-msvc',
    };
  }
  if (platform === 'linux' && arch === 'x64') {
    const glibc = report && report.header && report.header.glibcVersionRuntime;
    if (typeof glibc !== 'string' || glibc.trim() === '') {
      throw failure('UNSUPPORTED_LIBC', 'Linux musl and unidentified libc runtimes are not supported by this release. Use a Linux x64 GNU/glibc environment. No binary will be downloaded or compiled.');
    }
    return {
      packageName: 'boring-moke-cli-linux-x64-gnu',
      binaryRelative: 'bin/bmcli',
      target: 'x86_64-unknown-linux-gnu',
    };
  }
  if (platform === 'darwin' && (arch === 'arm64' || arch === 'x64')) {
    return {
      packageName: `boring-moke-cli-darwin-${arch}`,
      binaryRelative: 'bin/bmcli',
      target: arch === 'arm64' ? 'aarch64-apple-darwin' : 'x86_64-apple-darwin',
    };
  }
  throw failure('UNSUPPORTED_PLATFORM', `Unsupported platform: ${platform}/${arch}. This release supports Windows x64, Linux x64 GNU/glibc, and macOS arm64/x64. No binary will be downloaded or compiled.`);
}

/**
 * Return an absolute native executable path. Test-only dependency injection uses
 * an explicit options object; environment variables cannot override the binary.
 */
function resolveBinary(options = {}) {
  const platform = options.platform === undefined ? process.platform : options.platform;
  const arch = options.arch === undefined ? process.arch : options.arch;
  let report = options.report;
  if (platform === 'linux' && report === undefined) {
    try {
      report = process.report && typeof process.report.getReport === 'function'
        ? process.report.getReport()
        : undefined;
    } catch {
      throw failure('UNSUPPORTED_LIBC', 'Cannot identify the Linux libc runtime. This release requires Linux x64 GNU/glibc; musl is not supported.');
    }
  }
  const selected = selectPlatform(platform, arch, report);
  const resolvePackage = options.resolvePackage || require.resolve;
  let packageFile;
  try {
    packageFile = resolvePackage(`${selected.packageName}/package.json`);
  } catch {
    throw failure('PLATFORM_PACKAGE_MISSING', `Required native package ${selected.packageName}@${rootPackage.version} is missing. ${reinstallHint()}`);
  }

  let nativePackage;
  try {
    nativePackage = JSON.parse(fs.readFileSync(packageFile, 'utf8'));
  } catch {
    throw failure('PLATFORM_PACKAGE_INVALID', `Cannot read the installed native package metadata for ${selected.packageName}. ${reinstallHint()}`);
  }
  if (!nativePackage || typeof nativePackage !== 'object' || Array.isArray(nativePackage) || typeof nativePackage.version !== 'string') {
    throw failure('PLATFORM_PACKAGE_INVALID', `The installed native package metadata for ${selected.packageName} is invalid. ${reinstallHint()}`);
  }
  if (nativePackage.version !== rootPackage.version) {
    throw failure('PLATFORM_VERSION_MISMATCH', `Native package ${selected.packageName} must have version ${rootPackage.version}; the installed version does not match. ${reinstallHint()}`);
  }
  const binary = path.resolve(path.dirname(packageFile), selected.binaryRelative);
  try {
    if (!fs.statSync(binary).isFile()) throw new Error('not a file');
  } catch {
    throw failure('BINARY_NOT_FOUND', `The native executable is missing from ${selected.packageName}@${rootPackage.version}. ${reinstallHint()}`);
  }
  if (platform !== 'win32') {
    try {
      fs.accessSync(binary, fs.constants.X_OK);
    } catch {
      throw failure('BINARY_NOT_EXECUTABLE', `The installed native executable is not executable. Reinstall the package with an npm client that preserves executable file permissions. ${reinstallHint()}`);
    }
  }
  return binary;
}

module.exports = { selectPlatform, resolveBinary };
