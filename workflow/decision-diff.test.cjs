const assert = require('node:assert/strict');
const {spawnSync} = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const vm = require('node:vm');
const {test} = require('node:test');

const script = path.join(__dirname, 'decision-diff.cjs');
const pathCargo = '/from-path/cargo';
const homeCargo = '/cargo-home/bin/cargo';
const runnerCargo = '/home/runner/.cargo/bin/cargo';

test('timeouts and overflow kill a preview that ignores SIGTERM', () => {
  for (const flood of [false, true]) {
    // An outer hard deadline keeps a regression from hanging the test suite.
    const probe = spawnSync(process.execPath, ['-e', `
      const {run} = require(${JSON.stringify(script)});
      const child = "process.on('SIGTERM', () => {}); " +
        ${JSON.stringify(flood ? "setInterval(() => process.stdout.write('x'.repeat(8192)), 1)" : 'setInterval(() => {}, 10)')};
      const result = run(process.execPath, ['-e', child], {timeout: 500, maxBuffer: 1024});
      console.log(JSON.stringify({code: result.error?.code, signal: result.signal}));
    `], {encoding: 'utf8', timeout: 5000, killSignal: 'SIGKILL'});
    assert.equal(probe.status, 0, probe.stderr);
    assert.deepEqual(JSON.parse(probe.stdout), {
      code: flood ? 'ENOBUFS' : 'ETIMEDOUT', signal: 'SIGKILL',
    });
  }
});

function reportProbe({noisyBuild = false, buildFails = false, executables = [pathCargo], env = {PATH: '/from-path'}} = {}) {
  const output = [];
  const calls = [];
  let exitCode = 0;
  const longLines = ('é'.repeat(2048) + '\n').repeat(20);
  const source = fs.readFileSync(script, 'utf8');
  const stream = {write: (text) => output.push(text)};
  const context = {
    require: (name) => name === 'node:fs' ? {
      ...fs,
      statSync: () => ({isFile: () => true}),
      accessSync: (file, mode) => {
        assert.equal(mode, fs.constants.X_OK);
        if (!executables.includes(file)) throw new Error('not executable');
      },
    } : name === 'node:child_process' ? {
      spawnSync: (command, args, options) => {
        calls.push({command, args, options});
        if (command === 'git') return {status: 0, stdout: 'revision\n'};
        if (args[0] === '--version') return {status: 0};
        if (args[0] === 'build') return {
          status: buildFails ? 1 : 0, stdout: noisyBuild ? longLines : '', stderr: noisyBuild ? longLines : '',
        };
        if (command === 'diff') return {status: 1, stdout: longLines.repeat(3), stderr: longLines};
        return {status: 1, stdout: 'summary:' + longLines, stderr: longLines};
      },
    } : require(name),
    module: {}, __filename: script, Buffer,
    process: {stdout: stream, stderr: stream, env, exit: (code) => { exitCode = code; throw stopped; }},
  };
  const stopped = new Error('process.exit');
  try {
    vm.runInNewContext(source + '\nmain([".", "."]);', context);
  } catch (error) {
    if (error !== stopped) throw error;
  }
  return {output: output.join(''), calls, exitCode};
}

test('long-line failures and noisy builds share one report budget', () => {
  for (const options of [{}, {noisyBuild: true}, {noisyBuild: true, buildFails: true}]) {
    const {output, calls, exitCode} = reportProbe(options);
    assert.equal(exitCode, options.buildFails ? 1 : 0);
    assert.ok(Buffer.byteLength(output) <= 24 * 1024, Buffer.byteLength(output));
    assert.ok(output.includes(options.buildFails ? 'cargo build failed' : 'head: exit 1'));
    for (const {options: childOptions} of calls) {
      assert.equal(childOptions.killSignal, 'SIGKILL');
      assert.ok(childOptions.maxBuffer > 0);
      assert.ok(childOptions.timeout > 0);
      assert.notEqual(childOptions.stdio?.[1], 'inherit');
      assert.notEqual(childOptions.stdio?.[2], 'inherit');
    }
  }
});

test('both builds use the first executable Cargo in PATH, CARGO_HOME, or the runner image', () => {
  for (const executables of [[pathCargo, homeCargo, runnerCargo], [homeCargo, runnerCargo], [runnerCargo]]) {
    const [expected] = executables;
    const env = {PATH: '/missing:/from-path', CARGO_HOME: '/cargo-home', HOME: '/tmp/opencode', GH_TOKEN: 'fixture'};
    const {output, calls, exitCode} = reportProbe({env, executables});
    assert.equal(exitCode, 0);
    const firstLine = output.split('\n')[0];
    assert.ok(firstLine.endsWith(`cargo ${expected}`), firstLine);
    const builds = calls.filter(({args}) => args[0] === 'build');
    assert.equal(builds.length, 2);
    for (const {command, options} of builds) {
      assert.equal(command, expected);
      assert.equal(options.env.RUSTUP_HOME, expected === runnerCargo ? '/home/runner/.rustup' : undefined);
      assert.equal(options.env.PATH, expected === pathCargo ? env.PATH : `${path.dirname(expected)}:${env.PATH}`);
      assert.equal(options.env.HOME, env.HOME);
      assert.equal(options.env.CARGO_HOME, env.CARGO_HOME);
      assert.equal(options.env.GH_TOKEN, undefined);
    }
  }
});

test('missing Cargo is reported before attempting either build', () => {
  const {output, calls, exitCode} = reportProbe({executables: [], env: {}});
  assert.equal(exitCode, 1);
  assert.match(output, /^decision-diff: no Rust toolchain\b/);
  assert.equal(calls.length, 0);
});

test('unusable Cargo entries do not mask a later one, and rustc is left to Cargo', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'decision-diff-cargo-'));
  t.after(() => fs.rmSync(dir, {recursive: true}));
  const bin = (name) => path.join(dir, name);
  for (const name of ['broken', 'failing', 'unbuildable', 'later', 'home', 'home/bin', 'tools', 'base', 'head']) fs.mkdirSync(bin(name));
  // No rustc anywhere: this Cargo "builds" a binary that previews from the fixture.
  const working = '#!/bin/sh\n[ "$1" = --version ] && exit 0\n/bin/mkdir -p target/debug\n'
    + 'printf \'#!/bin/sh\\necho "summary: replayed $PWD"\\n\' > target/debug/agent-board\n'
    + '/bin/chmod +x target/debug/agent-board\n';
  fs.writeFileSync(bin('broken/cargo'), '#!/nonexistent/interpreter\n', {mode: 0o755});
  fs.writeFileSync(bin('failing/cargo'), '#!/bin/sh\nexit 99\n', {mode: 0o755});
  fs.writeFileSync(bin('unbuildable/cargo'), '#!/bin/sh\n[ "$1" = --version ] && exit 0\nexit 37\n', {mode: 0o755});
  fs.writeFileSync(bin('later/cargo'), working, {mode: 0o755});
  fs.writeFileSync(bin('home/bin/cargo'), working, {mode: 0o755});
  // The script's diff, without the system Cargo that shares its directory.
  fs.symlinkSync(spawnSync('sh', ['-c', 'command -v diff'], {encoding: 'utf8'}).stdout.trim(), bin('tools/diff'));
  const base = bin('base');
  const head = bin('head');
  for (const [entries, expected, built] of [
    [['broken', 'failing', 'later'], bin('later/cargo'), true],
    [['broken', 'failing'], bin('home/bin/cargo'), true],
    // A Cargo that starts but cannot build is reported, not skipped.
    [['broken', 'unbuildable', 'later'], bin('unbuildable/cargo'), false],
  ]) {
    const PATH = [...entries, 'tools'].map(bin).join(path.delimiter);
    const result = spawnSync(process.execPath, [script, base, head, 'config.json', 'recording.json'], {
      env: {PATH, CARGO_HOME: bin('home')}, encoding: 'utf8', timeout: 10000, killSignal: 'SIGKILL',
    });
    assert.ok(result.stdout.includes(`cargo ${expected}\n`), result.stdout);
    if (!built) {
      assert.equal(result.status, 1, result.stderr);
      assert.match(result.stderr, /cargo build failed .* \(37\)/);
      continue;
    }
    assert.equal(result.status, 0, result.stderr);
    assert.ok(result.stdout.includes(`base: exit 0, summary: replayed ${base}\n`), result.stdout);
    assert.ok(result.stdout.includes(`head: exit 0, summary: replayed ${head}\n`), result.stdout);
  }
});
