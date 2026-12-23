// Снимки окна настроек для README, светлые и тёмные.
//
//   cargo build --profile quick --no-default-features --example panel_sim
//   node scripts/panel_shots.cjs docs [программа.exe …]
//
// Программы из списка попадают на снимок с настоящими иконками.
const browsers = require(process.env.PLAYWRIGHT || 'playwright');
const { openPanel } = require('./panel_page.cjs');
const path = require('path');
const [out, ...files] = process.argv.slice(2);

async function take(browser, dark) {
  const panel = await openPanel(browser, { dark, scale: 2 });
  const { page, type, tell, go, settle } = panel;
  await page.evaluate(() => {
    window.picked = [];
    const usual = receive;
    window.receive = message => message.type === 'chosen' ? picked.push(message.app) : usual(message);
  });
  for (const file of files) await tell({ file });
  const apps = await page.evaluate(() => picked);
  const id = name => apps.find(app => app.id.startsWith(name))?.id ?? `${name}.exe`;

  await type('Договорились встретится завтра ', id('telegram'));
  await type('ghbdtn rfr ltkf ', id('chrome'));
  await type('Настройки програмы ', id('code'));
  await type('Привет, сегдня ', id('telegram'));
  await tell({ cmd: 'mode', app: id('winword'), mode: 'off' });
  for (const name of ['overview', 'apps']) {
    await go(name);
    await settle();
    await page.evaluate(open => receive({ type: 'apps', open, installed: [] }), apps);
    await page.screenshot({ path: path.join(out, `${name}-${dark ? 'dark' : 'light'}.png`) });
  }
  await panel.close();
  return panel.errors;
}

(async () => {
  const browser = await browsers[process.env.BROWSER || 'chromium'].launch();
  const errors = (await Promise.all([false, true].map(dark => take(browser, dark)))).flat();
  await browser.close();
  errors.forEach(error => console.error(error));
  process.exit(errors.length ? 1 : 0);
})();
