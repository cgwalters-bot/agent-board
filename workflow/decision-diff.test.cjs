const assert = require('node:assert/strict');
const {spawnSync} = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const vm = require('node:vm');
const {test} = require('node:test');

const script = path.join(__dirname, 'decision-diff.cjs');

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

function reportProbe({noisyBuild = false, buildFails = false} = {}) {
  const output = [];
  const calls = [];
  let exitCode = 0;
  const longLines = ('é'.repeat(2048) + '\n').repeat(20);
  const source = fs.readFileSync(script, 'utf8');
  const stream = {write: (text) => output.push(text)};
  const context = {
    require: (name) => name === 'node:child_process' ? {
      spawnSync: (command, args, options) => {
        calls.push({command, args, options});
        if (command === 'git') return {status: 0, stdout: 'revision\n'};
        if (args[0] === 'build') return {
          status: buildFails ? 1 : 0, stdout: noisyBuild ? longLines : '', stderr: noisyBuild ? longLines : '',
        };
        if (command === 'diff') return {status: 1, stdout: longLines.repeat(3), stderr: longLines};
        return {status: 1, stdout: 'summary:' + longLines, stderr: longLines};
      },
    } : require(name),
    module: {}, __filename: script, Buffer,
    process: {stdout: stream, stderr: stream, env: {}, exit: (code) => { exitCode = code; throw stopped; }},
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

function cargoFixture(t) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'decision-diff-cargo-'));
  t.after(() => fs.rmSync(dir, {recursive: true}));
  const at = (name) => path.join(dir, name);
  for (const name of ['tools', 'base', 'head', 'sandbox-home']) fs.mkdirSync(at(name));
  // Relocate only the fixed runner mount so the CLI exercises real file lookup
  // and process execution without writing to or relying on /home/runner.
  const source = fs.readFileSync(script, 'utf8');
  const runnerHome = "const RUNNER_HOME = '/home/runner';";
  assert.ok(source.includes(runnerHome));
  fs.writeFileSync(at('decision-diff.cjs'), source.replace(runnerHome, `const RUNNER_HOME = ${JSON.stringify(at('runner'))};`));
  // The script's diff, without the system Cargo that shares its directory.
  fs.symlinkSync(spawnSync('sh', ['-c', 'command -v diff'], {encoding: 'utf8'}).stdout.trim(), at('tools/diff'));
  return {
    at,
    cargo: (name, body) => {
      fs.mkdirSync(path.dirname(at(name)), {recursive: true});
      fs.writeFileSync(at(name), `#!/bin/sh\nset -eu\n${body}\n`, {mode: 0o755});
    },
    run: (...dirs) => spawnSync(process.execPath, [at('decision-diff.cjs'), at('base'), at('head')], {
      cwd: at('head'),
      env: {
        PATH: [...dirs, at('tools')].join(path.delimiter), CARGO_HOME: at('cargo-home'),
        HOME: at('sandbox-home'), GH_TOKEN: 'fixture', GITHUB_TOKEN: 'fixture', DISPATCH_TOKEN: 'fixture',
      },
      encoding: 'utf8', timeout: 10000, killSignal: 'SIGKILL',
    }),
  };
}

function fakeBuild(label) {
  return '/bin/mkdir -p target/debug\n'
    + `printf '#!/bin/sh\\necho "summary: ${label}"\\n' > target/debug/agent-board\n`
    + '/bin/chmod +x target/debug/agent-board';
}

for (const [scenario, version] of [['relative PATH Cargo', 0], ['cold PATH Cargo', 99]]) {
  test(`${scenario} builds from each checkout`, (t) => {
    const {cargo, run} = cargoFixture(t);
    for (const side of ['base', 'head']) {
      // A cold proxy can build even though it can't answer the offline probe.
      cargo(`${side}/bin/cargo`, `[ "$1" = --version ] && exit ${version}\n${fakeBuild(side)}`);
    }
    const result = run('bin');
    assert.equal(result.status, 0, result.stderr);
    for (const side of ['base', 'head']) assert.match(result.stdout, new RegExp(`${side}: exit 0, summary: ${side}`));
    assert.match(result.stdout, /-summary: base\n\+summary: head/);
  });
}

test('a PATH Cargo build error is not a missing toolchain', (t) => {
  const {at, cargo, run} = cargoFixture(t);
  cargo('tools/cargo', 'exit 37');
  cargo('cargo-home/bin/cargo', `[ "$1" = --version ] && exit 0\n${fakeBuild('fallback')}`);
  const result = run();
  assert.equal(result.status, 1, result.stdout);
  assert.ok(result.stderr.includes(`cargo build failed in ${at('base')} (37)`), result.stderr);
});

test('a missing head Cargo does not hide the completed base replay', (t) => {
  const {at, cargo, run} = cargoFixture(t);
  cargo('base/bin/cargo', fakeBuild('base'));
  const result = run('bin');
  assert.equal(result.status, 1, result.stdout);
  assert.match(result.stdout, /base: exit 0, summary: base/);
  assert.ok(result.stderr.includes(`cargo build failed in ${at('head')} (ENOENT)`), result.stderr);
});

test('the CLI uses CARGO_HOME, then the hosted fallback, or reports a missing toolchain', (t) => {
  const {at, cargo, run} = cargoFixture(t);
  const checks = `
[ "$HOME" = "${at('sandbox-home')}" ]
[ "$CARGO_HOME" = "${at('cargo-home')}" ]
[ -z "\${GH_TOKEN+x}\${GITHUB_TOKEN+x}\${DISPATCH_TOKEN+x}" ]
[ "\${PATH%%:*}" = "\${0%/*}" ]
`;
  cargo('runner/.cargo/bin/cargo', `
if [ -z "\${RUSTUP_HOME+x}" ]; then
  printf '%s\n' "error: rustup could not choose a version of cargo to run, because one wasn't specified explicitly, and no default is configured." >&2
  exit 1
fi
${checks}
[ "$RUSTUP_HOME" = "${at('runner/.rustup')}" ]
if [ "$1" = --version ]; then
  [ "$PWD" = "${at('base')}" ] && [ "$RUSTUP_AUTO_INSTALL" = 0 ]
  exit
fi
${fakeBuild('runner')}`);
  cargo('cargo-home/bin/cargo', `${checks}
[ -z "\${RUSTUP_HOME+x}" ]
[ "$1" = --version ] && exit 0
${fakeBuild('cargo-home')}`);
  cargo('non-executable/cargo', 'exit 99');
  fs.chmodSync(at('non-executable/cargo'), 0o644);
  cargo('missing-component/cargo', `
printf '%s\n' "error: 'cargo' is not installed for the toolchain 'stable-x86_64-unknown-linux-gnu'." >&2
exit 1`);
  for (const [label, remove, dirs] of [
    ['cargo-home', null, []],
    ['runner', 'cargo-home', []],
    ['runner', null, [at('runner/.cargo/bin')]],
    ['runner', null, [at('non-executable')]],
    ['runner', null, [at('missing-component')]],
    [null, 'runner', []],
    [null, null, [at('missing-component')]],
  ]) {
    if (remove) fs.rmSync(at(remove), {recursive: true});
    const result = run(...dirs);
    if (!label) {
      assert.equal(result.status, 1, result.stdout);
      assert.match(result.stderr, /^decision-diff: no Rust toolchain\b/);
      assert.doesNotMatch(result.stdout, /(?:base|head): exit/);
      continue;
    }
    assert.equal(result.status, 0, result.stderr);
    const command = label === 'runner' ? 'runner/.cargo/bin/cargo' : 'cargo-home/bin/cargo';
    for (const side of ['base', 'head']) {
      assert.ok(result.stdout.includes(`${side} cargo: ${at(command)}\n`), result.stdout);
      assert.ok(result.stdout.includes(`${side}: exit 0, summary: ${label}\n`), result.stdout);
    }
  }
});
