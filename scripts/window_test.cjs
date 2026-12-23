// Проверяет настоящую программу с настоящим окном настроек.
//
//   npm i playwright
//   node scripts/window_test.cjs <папка с программой> [--visible] [--shots <папка>]
//
// Обычно всё происходит на невидимом рабочем столе и человеку не мешает. С --visible —
// на обычном: добавляются настоящие клавиши, мышь, автозапуск и второй запуск. Это для
// пустой машины: проверка печатает сама и меняет автозапуск.
const { spawn, execFileSync } = require('child_process');
const fs = require('fs'), net = require('net'), os = require('os'), path = require('path'), readline = require('readline');
const { chromium } = require(process.env.PLAYWRIGHT || 'playwright');

const args = process.argv.slice(2);
const visible = args.includes('--visible');
const shots = args.includes('--shots') && args[args.indexOf('--shots') + 1];
const dir = path.resolve(args[0]);
const program = path.join(dir, 'smart_keys.exe');
const dicts = [path.join(dir, 'dictionaries'), path.join(__dirname, '..', 'dictionaries')].find(d => fs.existsSync(path.join(d, 'ru.skd')));
const own = fs.mkdtempSync(path.join(os.tmpdir(), 'smart_keys_window_'));
const config = path.join(own, 'config.json');
const port = 9341;

const sleep = ms => new Promise(r => setTimeout(r, ms));
const failed = [];
const check = (name, ok, more = '') => { if (!ok) failed.push(name); console.log(ok ? '  ok ' : 'СБОЙ ', name, more); };
/** Ждёт, пока `what` вернёт что-нибудь: [ответ, сколько ждали]. */
const until = async (what, limit = 8000) => {
  const start = Date.now();
  for (;;) {
    const value = await what();
    if (value) return [value, Date.now() - start];
    if (Date.now() - start > limit) return [null, limit];
    await sleep(50);
  }
};
const saved = () => { try { return JSON.parse(fs.readFileSync(config, 'utf8')); } catch { return {}; } };
const registry = (key, name) => {
  try { return execFileSync('reg', ['query', `HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\${key}`, '/v', name], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }); }
  catch { return ''; }
};
/** Процессы окна вместе с движком браузера: память и соединения наружу. */
const measure = (pid, main) => JSON.parse(execFileSync('powershell', ['-NoProfile', '-Command', `
  $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId; $ids = @(${pid})
  do { $n = $ids.Count; $ids = @($ids + ($all | Where-Object { $ids -contains $_.ParentProcessId }).ProcessId | Select-Object -Unique) } while ($ids.Count -gt $n)
  $net = @(Get-NetTCPConnection -ErrorAction SilentlyContinue | Where-Object { ($ids + ${main}) -contains $_.OwningProcess -and $_.RemoteAddress -notin '127.0.0.1', '::1', '0.0.0.0', '::' })
  @{ window = [int]((Get-Process -Id $ids | Measure-Object PrivateMemorySize64 -Sum).Sum / 1MB); main = [int]((Get-Process -Id ${main}).PrivateMemorySize64 / 1MB)
     net = @($net | ForEach-Object { (Get-Process -Id $_.OwningProcess).ProcessName + ' ' + $_.RemoteAddress + ':' + $_.RemotePort }) } | ConvertTo-Json -Compress`], { encoding: 'utf8' }));

/** Свободен ли порт: иначе ответит окно, оставшееся от прошлого запуска. */
const portIsFree = () => new Promise(done => {
  const server = net.createServer().once('error', () => done(false)).once('listening', () => server.close(() => done(true)));
  server.listen(port, '127.0.0.1');
});

(async () => {
  if (!await portIsFree()) throw new Error(`порт ${port} занят: закройте окно от прошлой проверки`);
  const started = Date.now();
  const helper = spawn('python', [path.join(__dirname, 'window_helper.py'), visible ? 'visible' : 'hidden', program,
    '--config', config, '--dicts', dicts, ...(visible ? ['--accept-injected'] : ['--no-mutex'])], {
    env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`, PYTHONUTF8: '1' },
    stdio: ['pipe', 'pipe', 'inherit'],
  });
  const lines = readline.createInterface({ input: helper.stdout })[Symbol.asyncIterator]();
  const next = async () => (await lines.next()).value;
  const pid = await next();
  const ask = async text => { helper.stdin.write(text + '\n'); return next(); };
  /** Снимок экрана, чтобы разобраться со сбоем на чужой машине. */
  const screen = name => visible && shots && ask(`screen ${path.join(path.resolve(shots), `${name}.png`)}`);
  const shown = async () => { const a = await ask('window'); return a.includes('видно') && a; };
  const gone = async () => await ask('window') === 'нет';

  const [where] = await until(shown, 20000);
  check('окно открылось само при обычном запуске', where, `${where}, ${Date.now() - started} мс от запуска`);
  check('окно целиком на экране, над панелью задач', where?.endsWith('целиком'));

  const connect = async () => {
    const [browser] = await until(() => chromium.connectOverCDP(`http://127.0.0.1:${port}`).catch(() => null), 30000);
    if (!browser) { await screen('no-page'); throw new Error('страница окна не отвечает'); }
    const [page] = await until(() => browser.contexts()[0]?.pages()[0]);
    // Иначе Playwright подменяет тему системы на светлую.
    await page.emulateMedia({ colorScheme: null, reducedMotion: null });
    await page.waitForFunction(() => document.querySelector('#state-title')?.textContent);
    return { browser, page };
  };
  let { browser, page } = await connect();
  const errors = [];
  page.on('pageerror', e => errors.push(String(e)));
  const text = selector => page.textContent(selector);
  const snap = name => shots && page.screenshot({ path: path.join(shots, `${name}.png`) });

  const dark = await page.evaluate(() => matchMedia('(prefers-color-scheme: dark)').matches);
  check('тема как в системе', dark === registry('Themes\\Personalize', 'AppsUseLightTheme').includes('0x0'), dark ? 'тёмная' : 'светлая');
  check('шрифт свой', await page.evaluate(() => [...document.fonts].some(f => f.family === 'Onest' && f.status === 'loaded')));
  await snap('start');

  // Настройка со страницы попадает в файл.
  await page.click('[data-go=fixes]');
  await page.click('[data-flag=sound_on_secret]');
  check('переключатель записан в файл', (await until(() => saved().sound_on_secret === false))[0]);
  await page.click('#boldness [data-value=careful]');
  check('смелость записана', (await until(() => saved().boldness === 'careful'))[0]);
  await page.click('[data-go=words]');
  await page.fill('#new-words', 'вайбкодинг, такопи'); await page.keyboard.press('Enter');
  check('слова записаны', (await until(() => saved().user_words?.join() === 'вайбкодинг,такопи'))[0]);
  await page.click('[data-go=apps]');
  await page.click('#apps-known summary >> nth=5'); await page.click('[data-key="cmd.exe"] [data-value=off]');
  check('режим программы записан', (await until(() => saved().excluded_processes?.includes('cmd.exe')))[0]);
  if (visible) {
    // Только на чужом компьютере: об ошибках окно выбора сообщает звуком, а он слышен и с
    // невидимого рабочего стола.
    await page.click('#choose-app');
    const picked = await ask('dialog C:\\Windows\\regedit.exe');
    check('программа выбрана файлом', (await until(() => saved().excluded_processes?.includes('regedit.exe')))[0], `окно выбора: ${picked}`);
  }
  if (failed.length) await screen('failed');
  await page.click('[data-go=overview]'); await page.click('#power');
  check('выключено', (await until(() => saved().enabled === false))[0] && await text('#state-title') === 'Выключено');
  await page.click('#power');
  await until(() => saved().enabled);

  // Правка файла руками видна в окне.
  fs.writeFileSync(config, JSON.stringify({ ...saved(), min_word_len: 5, boldness: 'normal' }));
  const [seen, ms] = await until(() => page.evaluate(() => document.querySelector('#min-len output').textContent === '5'), 12000);
  check('правка файла руками подхвачена', seen, `${ms} мс`);

  if (visible) {
    const point = async selector => {
      const box = await page.locator(selector).boundingBox(), scale = await page.evaluate(() => devicePixelRatio);
      return [box.x + box.width / 2, box.y + box.height / 2].map(v => Math.round(v * scale)).join(' ');
    };
    const field = () => page.inputValue('#try');
    const typed = async want => (await until(async () => await field() === want, 3000))[0];
    check('щелчок мышью по полю «Попробуйте»', await ask(`click ${await point('#try')}`) === 'True');
    await ask('type ru првиет, сеглдня хорошая погода ');
    check('опечатки исправлены прямо в окне', await typed('привет, сегодня хорошая погода '), await field());
    check('последнее исправление показано', await text('#keys-fixed') !== '', await text('#demo-note'));
    await snap('typed');
    await page.fill('#try', '');
    await ask(`click ${await point('#try')}`);
    await ask('type en ghbdtn rfr ltkf ');
    check('забытая раскладка исправлена', await typed('привет как дела '), await field());
    await screen('desktop');

    await page.click('[data-go=general]');
    await page.click('#autostart');
    check('автозапуск включён, без окна', (await until(() => /smart_keys\.exe.*--hidden/.test(registry('Run', 'SmartKeys'))))[0]);
    await page.click('#autostart');
    check('автозапуск выключен', (await until(() => !registry('Run', 'SmartKeys')))[0]);
    await page.click('[data-go=overview]');
  }
  check('ошибок на странице нет', !errors.length, errors.join('; '));

  // Движок Edge при запуске сам проверяет учётную запись Windows, как в любой другой
  // программе с ним; ключами это не отключается. Отвечаем за свои процессы.
  const { window, main, net: outside } = measure((await ask('window')).split(' ')[0], pid);
  check('программа и окно в сеть не ходят', !outside.some(line => line.startsWith('smart_keys')),
    `движок Edge: ${outside.join(', ') || 'тоже нет'}; память: программа ${main} МБ, открытое окно ${window} МБ`);

  // Закрыть и открыть снова.
  const reopen = async (name, how) => {
    await browser.close().catch(() => {});
    await ask('close');
    check('окно закрылось крестиком', (await until(gone))[0]);
    await sleep(300);
    await how();
    const [again, took] = await until(shown);
    check(name, again, `${took} мс`);
    ({ browser, page } = await connect());
    return again.split(' ')[0];
  };
  let last = await reopen('открылось щелчком по иконке', () => ask('left'));
  check('настройки на месте', await text('#min-len output') === '5');
  await ask('left'); await sleep(300);
  check('второй щелчок не открывает второе окно', (await ask('window')).split(' ')[0] === last);
  if (visible) {
    let code;
    last = await reopen('повторный запуск открыл окно', () => spawn(program, ['--config', config]).on('exit', c => { code = c; }));
    check('вторая копия сама закрылась', (await until(() => code === 0))[0]);
  }
  await browser.close().catch(() => {});

  // Основная программа пропала — окно закрывается само.
  await ask('end');
  const alive = () => { try { process.kill(Number(last), 0); return true; } catch { return false; } };
  check('без основной программы окно закрылось', (await until(() => !alive(), 5000))[0]);
  check('журнала сбоев нет', !fs.existsSync(path.join(own, 'smart_keys_crash.log')));
  helper.stdin.end();
  fs.rmSync(own, { recursive: true, force: true });
  console.log(failed.length ? `НЕ ПРОШЛО: ${failed.length}` : 'ВСЁ ПРОШЛО');
  process.exit(failed.length ? 1 : 0);
})().catch(e => { console.error(e.message); process.exit(2); });
