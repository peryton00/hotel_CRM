import { spawnSync } from 'node:child_process';
import { mkdirSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { resolve } from 'node:path';
import os from 'node:os';
const root = fileURLToPath(new URL('../../', import.meta.url));
const quick = process.argv.includes('--quick');
const output = resolve(root, 'performance-results');
mkdirSync(output, { recursive: true });
const git = (...args) => spawnSync('git', args, {cwd: root, encoding:'utf8'}).stdout?.trim();
const metadata = { started_at: new Date().toISOString(), revision: git('rev-parse','HEAD'),
  working_tree: git('status','--short'), node:process.version, platform:process.platform,
  cpu:os.cpus()[0]?.model, total_memory_bytes:os.totalmem(), mode:quick?'quick':'full', commands:[] };
const commands = [
  [process.execPath, ['--expose-gc', 'scripts/performance/session-baseline.mjs', ...(quick?['--quick']:[])]],
  ['cargo', ['test', '--locked', '--manifest-path', 'backend/api/Cargo.toml', '--test', 'performance_baseline', '--', '--ignored', '--nocapture', '--test-threads=1']],
  ['cargo', ['test', '--locked', '--manifest-path', 'backend/api/Cargo.toml', '--lib']],
  ['cargo', ['test', '--locked', '--manifest-path', 'backend/api/Cargo.toml', '--test', 'simulated_business_day']],
  ['cargo', ['test', '--locked', '--manifest-path', 'backend/api/Cargo.toml', '--test', 'domain_tests']],
  [process.execPath, ['frontend/restaurant-web/node_modules/@angular/cli/bin/ng.js', 'test', '--watch=false']],
];
if (process.argv.includes('--postgres')) {
  if (!process.env.P0_PG_URL) throw new Error('--postgres requires P0_PG_URL; no production URL fallback');
  commands.push(['cargo', ['test', '--locked', '--manifest-path', 'backend/api/Cargo.toml', '--test', 'performance_postgres', '--', '--ignored', '--nocapture', '--test-threads=1']]);
}
metadata.postgres = process.argv.includes('--postgres') ? 'requested' : 'not run: use --postgres with a disposable local database';
const childEnv = {...process.env, P0_QUICK:quick?'1':'0', P0_RESULTS_DIR:output};
for (const key of ['DATABASE_URL','LOCAL_DATABASE_URL','DEVICE_SYNC_URL','DEVICE_SYNC_TOKEN',
  'WHATSAPP_BRIDGE_URL','POS_TEST_DATABASE_URL','POS_SYNC_TEST_LOCAL_URL','POS_SYNC_TEST_CLOUD_URL','POS_SQLITE_TEST_CLOUD_URL']) delete childEnv[key];
let failed = false;
for (const [command, args] of commands) {
  console.log(`\nP0: ${command} ${args.join(' ')}`);
  const start = Date.now();
  const angular = args.some(arg => arg.includes('@angular/cli'));
  const actualArgs = angular ? [resolve(root,args[0]), ...args.slice(1)] : args;
  const result = spawnSync(command, actualArgs, {cwd:angular?resolve(root,'frontend/restaurant-web'):root,
    stdio:'inherit', env:childEnv });
  metadata.commands.push({command, args, exit_code:result.status, error:result.error?.message, elapsed_ms:Date.now()-start});
  if (result.status !== 0) failed = true;
  writeFileSync(resolve(output,'run.json'),JSON.stringify(metadata,null,2));
}
process.exitCode = failed ? 1 : 0;
