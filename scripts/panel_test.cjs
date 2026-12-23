// Проверяет окно настроек в браузере без окна: страница настоящая, движок настоящий.
//
//   cargo build --profile quick --no-default-features --example panel_sim
//   npm i playwright && npx playwright install chromium webkit
//   node scripts/panel_test.cjs                  # окно в Windows рисует Chromium
//   BROWSER=webkit node scripts/panel_test.cjs   # а в macOS и Linux — WebKit
const browsers = require(process.env.PLAYWRIGHT || 'playwright');
const { openPanel } = require('./panel_page.cjs');

const APPS = [
  { id: 'telegram.exe', name: 'Telegram' },
  { id: 'code.exe', name: 'Visual Studio Code' },
  { id: 'evil.exe', name: '<img src=x onerror="throw 1">' },
];
let bad = 0, count = 0;
const same = (name, got, want) => {
  count++;
  if (JSON.stringify(got) === JSON.stringify(want)) return;
  bad++;
  console.log(`НЕТ ${name}\n    получено: ${JSON.stringify(got)}\n    нужно:    ${JSON.stringify(want)}`);
};

const tests = {
  async 'примеры на странице правдивы'({ page, type, tell }) {
    const samples = await page.$$eval('[data-samples]', list => list.map(n => n.dataset.samples).join(', ').split(', ').map(s => s.split('→')));
    same('примеров', samples.length >= 5, true);
    for (const [typed, fixed] of samples) {
      const state = await type(`${typed} `, 'telegram.exe');
      same(`${typed} → ${fixed}`, [state.recent[0]?.typed, state.recent[0]?.fixed], [typed, fixed]);
      await tell({ cmd: 'clear_recent' });
    }
  },

  async 'выключатель и пауза'({ page, settle, sent }) {
    const title = () => page.textContent('#state-title');
    await page.click('#power'); await settle();
    same('выключено', [await title(), await page.getAttribute('#power', 'aria-checked'), await page.isVisible('[data-pause="15"]')], ['Выключено', 'false', false]);
    await page.click('#power'); await settle();
    same('включено', await title(), 'Работает');
    await page.click('[data-pause="60"]'); await settle();
    same('пауза', [await title(), sent.at(-1)], ['Пауза, ещё 60 мин', { cmd: 'pause', minutes: 60 }]);
    await page.click('#power'); await settle();
    same('пауза снята', await title(), 'Работает');
  },

  async 'последнее исправление клавишами'({ page, type, settle }) {
    const row = id => page.$$eval(`${id} kbd`, keys => keys.map(k => k.textContent + (k.className ? `:${k.className}` : '')).join(' '));
    const cases = {
      'првиет ': ['П Р В:miss И:miss Е Т', 'П Р И:hit В:hit Е Т'],
      'сегдня ': ['С Е Г :hole Д Н Я', 'С Е Г О:hit Д Н Я'],
      'програмы ': ['П Р О Г Р А М :hole Ы', 'П Р О Г Р А М М:hit Ы'],
      'впорядке ': ['В :hole space П О Р Я Д К Е', 'В  :hit space П О Р Я Д К Е'],
      'ghbdtn ': ['G:miss H:miss B:miss D:miss T:miss N:miss', 'П:hit Р:hit И:hit В:hit Е:hit Т:hit'],
    };
    for (const [text, want] of Object.entries(cases)) {
      await type(text, 'telegram.exe'); await settle();
      same(`клавиши «${text.trim()}»`, [await row('#keys-typed'), await row('#keys-fixed')], want);
    }
    same('подпись', await page.textContent('#demo-note'), 'Последнее исправление, Telegram, только что');
    same('счётчик', await page.textContent('#stats'), 'С запуска: 4 опечатки, 1 раскладка');
  },

  async 'не исправлять слово'({ page, type, settle }) {
    await type('сегдня ', 'telegram.exe'); await settle();
    same('слово на кнопке', await page.textContent('#demo-protect'), 'Не исправлять «сегдня»');
    await page.click('#demo-protect'); await settle();
    same('кнопка пропала', await page.isVisible('#demo-protect'), false);
    const before = await page.locator('#recent > *').count();
    await type('сегдня ', 'telegram.exe');
    same('больше не исправляется', await page.locator('#recent > *').count(), before);
    await page.click('#toast button'); await settle();
    await type('сегдня ', 'telegram.exe');
    same('отмена вернула исправление', await page.locator('#recent > *').count(), before + 1);
  },

  async 'возврат виден'({ page, type, settle, go }) {
    await type('првиет ⌫', 'telegram.exe'); await settle();
    same('подпись', await page.textContent('#demo-note'), 'Вы вернули «првиет»');
    same('в списке', (await page.textContent('#recent .meta')).startsWith('вы вернули, Telegram'), true);
    await type('дальше ', 'telegram.exe');
    await go('words');
    same('в словаре', [await page.isVisible('#returned-block'), await page.textContent('#returned-words b')], [true, 'првиет']);
    await page.click('#returned-words .link'); await settle();
    same('не трогать', [await page.isVisible('#returned-block'), await page.textContent('#kept-words .chip')], [false, 'првиет']);
  },

  async 'поле «Попробуйте»'({ page, settle, sent }) {
    await page.focus('#try'); await settle();
    same('открыто', sent.at(-1), { cmd: 'try', on: true, empty: true });
    await page.keyboard.type('абв'); await page.focus('#power'); await settle();
    same('закрыто', sent.at(-1), { cmd: 'try', on: false });
    await page.focus('#try'); await settle();
    same('непустое', sent.at(-1), { cmd: 'try', on: true, empty: false });
  },

  async 'программы'({ page, settle, go }) {
    await go('apps'); await settle();
    const names = await page.$$eval('#apps-running .app-name span', n => n.map(x => x.textContent));
    same('открытые', names, ['<img src=x onerror="throw 1">', 'Telegram', 'Visual Studio Code']);
    const mode = (box, id) => page.$eval(`${box} [data-key="${id}"] [aria-checked=true]`, n => n.dataset.value);
    same('режимы', [await mode('#apps-running', 'telegram.exe'), await mode('#apps-running', 'code.exe')], ['full', 'prose_only']);
    await page.click('#apps-running [data-key="telegram.exe"] [data-value=off]'); await settle();
    same('в исключениях', [await mode('#apps-own', 'telegram.exe'), await page.locator('#apps-own > *').count()], ['off', 1]);
    await page.click('#apps-own [data-key="telegram.exe"] [data-value=full]'); await settle();
    same('убрана из исключений', await page.locator('#apps-own .seg').count(), 0);

    // Файл выбирает окно; страница добавляет программу в исключения.
    await page.evaluate(() => receive({ type: 'chosen', app: { id: 'word.exe', name: 'Word', icon: null } })); await settle();
    same('добавлена файлом', [await mode('#apps-own', 'word.exe'), await page.textContent('#apps-own .app-cap')], ['off', 'W']);
    await page.click('#reset-apps'); await settle();
    same('сброшены', await page.locator('#apps-own .seg').count(), 0);
    await page.click('#toast button'); await settle();
    same('сброс отменён', await mode('#apps-own', 'word.exe'), 'off');

    await page.fill('#apps-search', 'visual'); await settle();
    same('поиск', [await page.locator('.app-name:visible').count(), await page.isVisible('#apps-own')], [3, false]);
    await page.fill('#apps-search', 'нет такой'); await settle();
    same('ничего не нашлось', await page.isVisible('#apps-none'), true);
    await page.fill('#apps-search', ''); await settle();

    await page.click('#apps-known summary >> nth=0'); await settle();
    const first = '#apps-known .list > * >> nth=0';
    await page.focus(`${first} >> [aria-checked=true]`);
    await page.keyboard.press('ArrowLeft'); await settle();
    same('стрелки меняют режим', await page.locator('#apps-own .seg').count(), 2);
  },

  async 'словарь'({ page, settle, go }) {
    await go('words');
    await page.fill('#new-words', 'Вайбкодинг, такопи  рилс'); await page.keyboard.press('Enter'); await settle();
    const words = () => page.$$eval('#own-words .chip', n => n.map(x => x.textContent));
    same('добавлены', [await words(), await page.inputValue('#new-words'), await page.textContent('#own-count')], [['вайбкодинг', 'рилс', 'такопи'], '', '3']);
    await page.click('#own-words .chip:nth-child(2) button'); await settle();
    same('удалено', await words(), ['вайбкодинг', 'такопи']);
    await page.click('#toast button'); await settle();
    same('возвращено', await words(), ['вайбкодинг', 'рилс', 'такопи']);
  },

  async 'исправления'({ page, settle, go, tell }) {
    await go('fixes');
    await page.click('[data-flag=layout_switch]'); await settle();
    same('подчинённая строка погасла', await page.$eval('[data-needs=layout_switch]', n => n.inert), true);
    await go('overview');
    same('описание', await page.textContent('#state-text'), 'Исправляет опечатки, когда вы ставите пробел.');
    await go('fixes');
    await page.click('[data-flag=autocorrect]'); await settle();
    same('исправлять нечего', await page.textContent('#side-state'), 'Исправлять нечего');
    await page.click('#boldness [data-value=bold]'); await settle();
    same('смелость', (await page.textContent('#boldness-text')).startsWith('Исправляет 65'), true);
    for (let i = 0; i < 4; i++) { await page.click('#min-len button >> nth=0', { force: true }); await settle(); }
    same('короче одной буквы нельзя', [await page.textContent('#min-len output'), await page.isDisabled('#min-len button >> nth=0')], ['1', true]);
    await tell({ extras: { unsupported: true } });
    same('лишнего в этой системе не показываем', await page.isVisible('[data-flag=auto_pause_fullscreen]'), false);
  },

  async 'общие'({ page, settle, go, sent, tell }) {
    await go('general');
    const combo = () => page.$$eval('#hotkey kbd', n => n.map(x => x.textContent).join('+'));
    same('сочетание', await combo(), 'Ctrl+Alt+P');
    await page.click('#hotkey');
    await page.keyboard.press('k'); await page.keyboard.press('Shift+K'); await settle();
    same('без Ctrl и Alt не берём', await page.textContent('#hotkey'), 'Нажмите сочетание…');
    await page.keyboard.press('Control+Shift+K'); await settle();
    same('записано', [await combo(), sent.at(-1)], ['Ctrl+Shift+K', { cmd: 'hotkey', text: 'Ctrl+Shift+K' }]);
    await page.click('#hotkey'); await page.keyboard.press('Escape');
    same('отменено', await combo(), 'Ctrl+Shift+K');
    await tell({ extras: { hotkey_ok: false } });
    same('занято', (await page.textContent('#hotkey-text')).includes('занято'), true);
    await page.click('#hotkey-clear'); await settle();
    same('убрано', await page.textContent('#hotkey'), 'Назначить');

    await page.click('#autostart'); await settle();
    same('автозапуск', await page.getAttribute('#autostart', 'aria-checked'), 'false');
    await tell({ extras: { autostart: null } });
    same('автозапуска нет', await page.isVisible('#autostart-row'), false);

    await page.click('#reset'); await page.click('text=Отмена');
    same('сброс отменён', sent.some(m => m.cmd === 'reset'), false);
    await page.click('#reset'); await page.click('text=Да, сбросить'); await settle();
    same('сброшено', [sent.at(-1), await combo()], [{ cmd: 'reset' }, 'Ctrl+Alt+P']);
    await page.click('#show-config'); await page.click('#open-site'); await settle();
    same('просьбы к окну', sent.slice(-2), [{ host: 'folder' }, { host: 'link', url: 'https://github.com/PushkinTV/smart-keys' }]);
    await page.click('#quit'); await page.click('text=Да, выйти'); await settle();
    same('выход', sent.at(-1), { cmd: 'quit' });
  },

  async 'не хватает доступа'({ page, tell, settle, sent }) {
    await tell({ extras: { needs: 'accessibility' } });
    same('сказано', [await page.isVisible('#banner'), await page.textContent('#state-title'), await page.isVisible('#power')], [true, 'Не работает', false]);
    await page.click('#banner button'); await settle();
    same('кнопка', sent.at(-1), { cmd: 'grant_access' });
    await tell({ extras: { needs: 'taken' } });
    same('без кнопки, когда она не поможет', [await page.isVisible('#banner b'), await page.isVisible('#banner button')], [true, false]);
    await tell({ extras: { needs: null } });
    same('всё в порядке', [await page.isVisible('#banner'), await page.textContent('#state-title')], [false, 'Работает']);
  },

  async 'у каждой системы свои слова'({ page, tell }) {
    const state = await tell({ extras: { needs: 'accessibility' } });
    const texts = async os => {
      await page.evaluate(m => receive(m), { ...state, os });
      return Promise.all(['#games-text', '#autostart-title', '#switch-layout-title'].map(id => page.textContent(id)));
    };
    const screen = 'Когда программа занимает весь экран. Браузеров и редакторов это не касается.';
    same('Windows', await texts('windows'), [screen, 'Запускать вместе с Windows', 'Переключать и раскладку Windows']);
    same('Linux', await texts('linux'), [screen, 'Запускать вместе с системой', 'Переключать и раскладку системы']);
    same('macOS', await texts('macos'), ['Игры узнаются по категории, которую указал разработчик.', 'Запускать вместе с macOS', 'Переключать и раскладку macOS']);
  },
};

/** Ничего не вылезает вбок ни на одной странице. */
async function fits({ page, go, settle, type, tell }, width) {
  await type('достопримечательнсти ghbdtn этовсё ', 'telegram.exe');
  await tell({ cmd: 'add_words', text: 'щ'.repeat(40) + ' ' + Array.from({ length: 30 }, (_, i) => 'слово' + 'я'.repeat(i % 7) + 'абвгд'[i % 5]).join(' ') });
  await tell({ cmd: 'mode', app: 'очень-длинное-название-программы-которое-никуда-не-помещается.exe', mode: 'off' });
  for (const name of ['overview', 'apps', 'words', 'fixes', 'general']) {
    await go(name); await settle();
    same(`${name} при ширине ${width}`, await page.$eval('main', m => m.scrollWidth <= m.clientWidth), true);
  }
}

(async () => {
  const browser = await browsers[process.env.BROWSER || 'chromium'].launch();
  const jobs = Object.entries(tests).map(([name, test]) => [name, test, {}]);
  for (const width of [780, 980, 1600]) jobs.push([`ширина ${width}`, p => fits(p, width), { width }]);
  await Promise.all(jobs.map(async ([name, test, options]) => {
    const panel = await openPanel(browser, { apps: APPS, ...options });
    try {
      await test(panel);
    } catch (e) {
      bad++;
      console.log(`НЕТ ${name}: ${e.message.split('\n').slice(0, 3).join(' ')}`);
    }
    same(`${name}: ошибок на странице`, panel.errors, []);
    await panel.close();
  }));
  await browser.close();
  console.log(bad ? `не прошло ${bad} из ${count}` : `прошло ${count}`);
  process.exit(bad ? 1 : 0);
})();
