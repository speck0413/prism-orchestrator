// End-to-end tests of the REAL app: build the binary with its UI embedded, start tauri-driver
// (which drives it through the platform's WebDriver, WebKitWebDriver on Linux) inside a virtual
// display (Xvfb), run e2e/app/*.spec.ts against it and clean up every process it started.
import { spawn, spawnSync } from 'node:child_process';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';

const SLUG = '{{project_slug}}';
const onLinux = process.platform === 'linux';

// `cargo install` puts tauri-driver in cargo's bin folder, which a non-login shell may not have.
const cargoBin = path.join(process.env.CARGO_HOME ?? path.join(os.homedir(), '.cargo'), 'bin');
process.env.PATH = `${process.env.PATH ?? ''}${path.delimiter}${cargoBin}`;

function has(command) {
  return spawnSync('sh', ['-c', `command -v ${command}`], { stdio: 'ignore' }).status === 0;
}

const missing = [];
if (!has('tauri-driver')) {
  missing.push('tauri-driver: run `cargo install tauri-driver --locked`.');
}
if (onLinux && !has('WebKitWebDriver')) {
  missing.push('WebKitWebDriver: on Debian or Ubuntu run `sudo apt install webkit2gtk-driver`.');
}
if (onLinux && !has('xvfb-run')) {
  missing.push('xvfb-run: on Debian or Ubuntu run `sudo apt install xvfb`.');
}
if (!onLinux) {
  missing.push(
    'These tests run on Linux (WebKitWebDriver under Xvfb); other systems need their own native WebDriver.',
  );
}
if (missing.length > 0) {
  console.error('The app end-to-end tests need:\n- ' + missing.join('\n- '));
  process.exit(1);
}

// Everything below runs inside a virtual display, so no window ever opens on the desktop, and on
// its own D-Bus session (WebKitGTK's automation needs a session bus of its own to talk to the app).
if (onLinux && !process.env.E2E_UNDER_XVFB) {
  const bus = has('dbus-run-session') ? ['dbus-run-session', '--'] : [];
  // The whole display tree (xvfb-run, Xvfb, the bus, everything below) runs in a process group of
  // its own, so it can be stopped by that group's handle however this script ends.
  const tree = spawn(
    'xvfb-run',
    ['-a', '-s', '-screen 0 1280x800x24', ...bus, process.execPath, ...process.argv.slice(1)],
    { stdio: 'inherit', detached: true, env: { ...process.env, E2E_UNDER_XVFB: '1' } },
  );
  const stopTree = () => {
    try {
      process.kill(-tree.pid, 'SIGTERM');
    } catch {
      // Already gone.
    }
  };
  process.on('exit', stopTree);
  process.on('SIGINT', () => process.exit(130));
  process.on('SIGTERM', () => process.exit(143));
  const code = await new Promise((resolve) => tree.on('exit', (status) => resolve(status ?? 1)));
  process.exit(code);
}

// The embedded UI (not the dev server) is what the binary shows with this feature.
const build = spawnSync(
  'cargo',
  ['build', '-p', `${SLUG}-app`, '--features', 'tauri/custom-protocol'],
  { stdio: 'inherit' },
);
if (build.status !== 0) process.exit(build.status ?? 1);

// Free ports picked at run time, never fixed ones: another suite (a parallel ticket, another
// project) may be running its own tauri-driver and WebKitWebDriver on this machine.
function freePort() {
  return new Promise((resolve, reject) => {
    const server = net.createServer();
    server.unref();
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => {
      const { port } = server.address();
      server.close(() => resolve(port));
    });
  });
}
const PORT = await freePort();
let NATIVE_PORT = await freePort();
while (NATIVE_PORT === PORT) NATIVE_PORT = await freePort();

const binary = path.resolve(process.env.CARGO_TARGET_DIR ?? 'target', 'debug', `${SLUG}-app`);
const driver = spawn(
  'tauri-driver',
  ['--port', String(PORT), '--native-port', String(NATIVE_PORT)],
  { stdio: 'inherit', detached: true },
);
let finished = false;
// The driver starts the app and WebKitWebDriver below it: stop the driver's whole group.
const stop = () => {
  if (!finished) {
    finished = true;
    try {
      process.kill(-driver.pid, 'SIGTERM');
    } catch {
      driver.kill('SIGTERM');
    }
  }
};
process.on('exit', stop);
process.on('SIGINT', () => process.exit(130));
process.on('SIGTERM', () => process.exit(143));

async function driverReady() {
  for (let attempt = 0; attempt < 100; attempt += 1) {
    const open = await new Promise((resolve) => {
      const socket = net.connect(PORT, '127.0.0.1');
      socket.once('connect', () => {
        socket.destroy();
        resolve(true);
      });
      socket.once('error', () => resolve(false));
    });
    if (open) return true;
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  return false;
}

if (!(await driverReady())) {
  console.error('tauri-driver did not start listening on port ' + PORT);
  stop();
  process.exit(1);
}

const tests = spawnSync('npx', ['playwright', 'test', '-c', 'playwright.app.config.ts'], {
  stdio: 'inherit',
  env: { ...process.env, APP_BINARY: binary, DRIVER_URL: `http://127.0.0.1:${PORT}` },
});
stop();
process.exit(tests.status ?? 1);
