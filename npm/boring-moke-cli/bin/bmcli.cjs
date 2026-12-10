#!/usr/bin/env node
'use strict';

const { spawn } = require('node:child_process');
const { constants } = require('node:os');
const { resolveBinary } = require('../lib/platform.cjs');

function launch() {
  let binary;
  try {
    binary = resolveBinary();
  } catch (error) {
    process.stderr.write(`BoringMokeCli: ${error.message}\n`);
    process.exitCode = 1;
    return;
  }

  let child;
  try {
    child = spawn(binary, process.argv.slice(2), {
      stdio: 'inherit',
      shell: false,
      windowsHide: true,
    });
  } catch (error) {
    process.stderr.write(`BoringMokeCli: Unable to start the native executable (${error.code || 'spawn failed'}). Reinstall boring-moke-cli with --include=optional.\n`);
    process.exitCode = 1;
    return;
  }

  const handlers = new Map();
  for (const signal of ['SIGINT', 'SIGTERM']) {
    const handler = () => {
      // Windows console Ctrl+C reaches the inherited native console as well.
      // child.kill('SIGINT') on Windows would forcibly terminate the Rust task.
      if (process.platform === 'win32' && signal === 'SIGINT') return;
      if (child.exitCode === null && child.signalCode === null) {
        try { child.kill(signal); } catch { /* The child may have already exited. */ }
      }
    };
    handlers.set(signal, handler);
    process.on(signal, handler);
  }
  const cleanup = () => {
    for (const [signal, handler] of handlers) process.removeListener(signal, handler);
  };
  child.once('error', error => {
    cleanup();
    // Do not print argv, environment variables, or provider credentials.
    process.stderr.write(`BoringMokeCli: Unable to start the native executable (${error.code || 'spawn failed'}). Reinstall boring-moke-cli with --include=optional.\n`);
    process.exitCode = 1;
  });
  child.once('exit', (code, signal) => {
    cleanup();
    process.exitCode = typeof code === 'number'
      ? code
      : 128 + ((constants.signals && constants.signals[signal]) || 1);
  });
}

launch();
