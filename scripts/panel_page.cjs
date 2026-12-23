// Открывает страницу окна настроек в браузере без окна и соединяет её с настоящим
// движком (examples/panel_sim.rs). Нужно проверкам и снимкам для README.
const { spawn, execFileSync } = require('child_process');
const readline = require('readline');
const path = require('path');

const root = path.join(__dirname, '..');
const exe = process.platform === 'win32' ? '.exe' : '';
const sim = process.env.PANEL_SIM || path.join(root, 'target', 'quick', 'examples', `panel_sim${exe}`);
const html = execFileSync(sim, ['--page'], { encoding: 'utf8', maxBuffer: 1 << 26 });

/**
 * apps — что ответить на вопрос об открытых программах: [{id, name, icon?}]; без него
 * окно узнает настоящие.
 */
async function openPanel(browser, { dark = false, width = 980, height = 700, scale = 1, apps = [], installed = [] } = {}) {
  const context = await browser.newContext({
    viewport: { width, height }, deviceScaleFactor: scale, colorScheme: dark ? 'dark' : 'light', reducedMotion: 'reduce',
  });
  const page = await context.newPage();
  page.setDefaultTimeout(5000);
  const errors = [], sent = [];
  page.on('pageerror', e => errors.push(String(e)));
  page.on('console', m => m.type() === 'error' && errors.push(m.text()));
  page.on('request', r => /^(data|about|blob):/.test(r.url()) || errors.push(`запрос в сеть: ${r.url()}`));

  const child = spawn(sim, [path.join(root, 'dictionaries')], { stdio: ['pipe', 'pipe', 'inherit'] });
  const lines = readline.createInterface({ input: child.stdout });
  const waiting = [];
  lines.on('line', line => waiting.shift()?.(line));
  /** Сообщение движку; возвращает, когда страница получила ответ. */
  const tell = message => new Promise(done => {
    waiting.push(async line => { await page.evaluate(m => receive(m), JSON.parse(line)); done(JSON.parse(line)); });
    child.stdin.write(JSON.stringify(message) + '\n');
  });

  let busy = Promise.resolve();
  await page.exposeFunction('toHost', text => {
    const message = JSON.parse(text);
    sent.push(message);
    if (message.cmd) busy = busy.then(() => tell(message));
    else if (message.host === 'apps' && apps) {
      const answer = { type: 'apps', open: apps, installed };
      busy = busy.then(() => page.evaluate(m => receive(m), answer));
    } else if (message.host === 'apps') busy = busy.then(() => tell(message));
  });
  await page.addInitScript(() => { window.ipc = { postMessage: text => window.toHost(text) }; });
  await page.route('**/*', route => route.fulfill({ contentType: 'text/html; charset=utf-8', body: html }));
  await page.goto('about:blank');
  await page.setContent(html);
  await page.waitForFunction(() => document.querySelector('#state-title').textContent !== '');

  return {
    page, errors, sent, tell,
    /** Дождаться, пока все команды страницы выполнены и нарисованы. */
    settle: async () => { await page.waitForTimeout(30); await busy; await page.waitForTimeout(30); await busy; },
    go: name => page.click(`[data-go=${name}]`),
    type: (text, app) => tell({ type: text, app }),
    close: async () => { child.stdin.end(); await context.close(); },
  };
}

module.exports = { openPanel };
