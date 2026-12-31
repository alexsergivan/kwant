// A test file ends when nothing in it is open any more. One forgotten browser, server or timer keeps it open for ever, and
// nothing says which file it is. `npm test` loads this file into every test file: one that is still open 2 minutes after its
// last test ends red, with its name and what is open. A file that ends by itself notices nothing.
// By hand: node --import ./tests/openTooLong.mjs --test tests/one.test.mjs (OPEN_TOO_LONG_MS sets a shorter time).
import { tracingChannel } from 'node:diagnostics_channel';
import { relative } from 'node:path';
import { pathToFileURL } from 'node:url';
import { isMainThread } from 'node:worker_threads';

const later = setTimeout; // tests put their own clock in its place
const file = process.argv[1] ?? '';
const limit = Number(process.env.OPEN_TOO_LONG_MS) || 120_000;

function whatIsOpen() {
  const handles = process._getActiveHandles?.() ?? [];
  const known = [process.stdin, process.stdout, process.stderr, ...handles.flatMap((h) => h.stdio ?? [])]; // a program's own pipes say nothing new
  const names = handles.filter((h) => !known.includes(h)).map((h) => (h.spawnfile ? `${h.spawnfile} (process ${h.pid})`
    : h.listening ? `a server on port ${h.address()?.port ?? h.address()}` : h.constructor?.name ?? 'something without a name'));
  const timers = process.getActiveResourcesInfo().filter((name) => name === 'Timeout').length;
  if (timers) names.push(`${timers} timer${timers > 1 ? 's' : ''}`);
  return names.join(', ') || process.getActiveResourcesInfo().join(', ') || 'nothing Node can name';
}

// Not in the process that only starts the test files, and not in a worker or another program a test starts.
if (isMainThread && !process.execArgv.includes('--test') && file.endsWith('.test.mjs')) {
  let loaded = false; // the whole file has been read: a late `await` between two tests is over
  let done = false; // every test known so far is done
  let clock;
  const look = () => {
    clearTimeout(clock);
    if (!loaded || !done) return;
    clock = later(() => {
      console.error(`${relative(process.cwd(), file)} is still open ${limit / 1000} s after its last test, so it ends red. Open: ${whatIsOpen()}`);
      // A program that lives on keeps the output open, and `npm test` would wait for it. After Playwright's own clean-up.
      const programs = (process._getActiveHandles?.() ?? []).filter((h) => h.spawnfile);
      process.once('exit', () => programs.forEach((p) => p.kill('SIGKILL')));
      process.exit(1);
    }, limit);
    clock.unref();
  };
  // Node runs its "<root>" each time all tests it knows are done; a test that is added later starts after that.
  tracingChannel('node.test').start.subscribe(({ name, nesting }) => {
    if (nesting === 0) { done = name === '<root>'; look(); }
  });
  // The same address gives the same module, so this only waits for the file and never runs it a second time. One
  // second later, so that Node itself is the first to load it. A file that can't be read is ended by Node.
  later(() => import(pathToFileURL(file)).catch(() => {}).then(() => { loaded = true; look(); }), 1000).unref();
}
