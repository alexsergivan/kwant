// santa-public: entry for https://kwant.si/p/<code>. The static page (p.html, a Pages rewrite) has no boot JSON and
// no other kit: it is always a Secret Santa on the kwant-santa Worker, same origin. Public mode: no socket, a look at
// most every 60 s while waiting for the draw (public/live.ts), no Santa asks, the "Made with kwant" strip.
import '../guest.css';
import './strip.css';
import { codeFrom } from '../api';
import { SantaApp } from '../santa/app';

const w = window;
const root = document.getElementById('app')!;
const code = codeFrom(w.location.pathname);

function store() {
  try {
    return w.localStorage;
  } catch {
    return null;
  }
}

const app = new SantaApp(
  root,
  {
    fetch: w.fetch.bind(w),
    // No WebSocket on purpose: the Worker has no /ws and every socket would count against the free tier.
    setTimeout: (f, ms) => w.setTimeout(f, ms),
    clearTimeout: (id) => w.clearTimeout(id),
    setInterval: (f, ms) => w.setInterval(f, ms),
    clearInterval: (id) => w.clearInterval(id),
    now: () => Date.now(),
    location: w.location,
    store: store(),
    pub: true,
    visible: () => document.visibilityState === 'visible',
  },
  code,
);
void app.start(undefined);
// Coming back to the page is when news is wanted: one look on visible, online and back-forward restore.
document.addEventListener('visibilitychange', () => {
  if (document.visibilityState === 'visible') app.wake();
});
w.addEventListener('online', () => app.wake());
w.addEventListener('pageshow', (e) => {
  if (e.persisted) app.wake();
});
