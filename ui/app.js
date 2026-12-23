'use strict';
// Поведение окна настроек. Само окно ничего не хранит: каждая кнопка посылает команду
// программе, та присылает состояние целиком, и страница рисуется по нему заново.

const $ = (what, where = document) => where.querySelector(what);
const all = (what, where = document) => [...where.querySelectorAll(what)];
const post = message => window.ipc.postMessage(JSON.stringify(message));
/** Команда программе. */
const tell = (cmd, data) => post({ cmd, ...data });
/** Просьба к самому окну: список программ, выбор файла, ссылка. */
const ask = (host, data) => post({ host, ...data });

let state = null;
/** Программы, о которых рассказала система: имя и иконка по идентификатору. */
const seen = new Map();
let running = [];

// ── Мелочи ─────────────────────────────────────────────────────────

function make(tag, props = {}, ...children) {
  const node = document.createElement(tag);
  for (const [name, value] of Object.entries(props)) {
    if (name.startsWith('on')) node.addEventListener(name.slice(2), value);
    else if (name in node) node[name] = value;
    else node.setAttribute(name, value);
  }
  node.append(...children);
  return node;
}

function icon(name) {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  const use = document.createElementNS('http://www.w3.org/2000/svg', 'use');
  use.setAttribute('href', `#i-${name}`);
  svg.append(use);
  return svg;
}

function set(node, text) {
  if (node.textContent !== text) node.textContent = text;
}

/** Обновляет список, не пересоздавая строки: иначе терялся бы фокус. */
function sync(box, items, keyOf, create, update = () => {}) {
  const old = new Map([...box.children].map(node => [node.dataset.key, node]));
  let at = box.firstElementChild;
  for (const item of items) {
    const key = String(keyOf(item));
    let node = old.get(key);
    if (node) {
      old.delete(key);
    } else {
      node = create(item);
      node.dataset.key = key;
    }
    update(node, item);
    if (node === at) at = at.nextElementSibling;
    else box.insertBefore(node, at);
  }
  old.forEach(node => node.remove());
}

function many(n, one, few, lots) {
  const tens = n % 100, ones = n % 10;
  if (tens > 10 && tens < 20) return `${n} ${lots}`;
  return `${n} ${ones === 1 ? one : ones > 1 && ones < 5 ? few : lots}`;
}

function ago(seconds) {
  if (seconds < 50) return 'только что';
  if (seconds < 3570) return `${Math.max(1, Math.round(seconds / 60))} мин назад`;
  if (seconds < 86400) return `${Math.round(seconds / 3600)} ч назад`;
  return `${Math.round(seconds / 86400)} дн. назад`;
}

function capital(id) {
  const name = id.replace(/\.exe$/, '');
  return name.charAt(0).toUpperCase() + name.slice(1);
}

function appName(id) {
  if (!id) return '';
  if (id === 'smart_keys_settings') return 'это окно';
  return seen.get(id)?.name ?? state.known.find(k => k.id === id)?.name ?? capital(id);
}

// ── Исправление: что было и что стало ──────────────────────────────

/** Ставит буквы двух слов друг под другом. Пары вида [было, стало]; пустая строка —
    буквы не хватало или она была лишней. */
function pairs(typed, fixed) {
  const a = [...typed], b = [...fixed];
  // Сколько правок нужно, чтобы превратить хвост a[i..] в b[j..].
  const cost = Array.from({ length: a.length + 2 }, () => new Array(b.length + 2).fill(Infinity));
  const steps = (i, j) => [
    [cost[i + 1]?.[j + 1] + (a[i] === b[j] ? 0 : 1), 1, 1],
    [a[i] === b[j + 1] && a[i + 1] === b[j] && i + 1 < a.length ? cost[i + 2][j + 2] + 1 : Infinity, 2, 2],
    [cost[i + 1]?.[j] + 1, 1, 0],
    [cost[i][j + 1] + 1, 0, 1],
  ];
  for (let i = a.length; i >= 0; i--) {
    for (let j = b.length; j >= 0; j--) {
      cost[i][j] = i === a.length && j === b.length ? 0 : Math.min(...steps(i, j).map(s => s[0]));
    }
  }
  const out = [];
  for (let i = 0, j = 0; i < a.length || j < b.length;) {
    const [, di, dj] = steps(i, j).find(s => s[0] === cost[i][j]);
    for (let k = 0; k < Math.max(di, dj); k++) out.push([di ? a[i + k] : '', dj ? b[j + k] : '']);
    i += di;
    j += dj;
  }
  return out;
}

/** «првиет → привет», изменённые буквы выделены. */
function fixText(typed, fixed) {
  const letters = pairs(typed, fixed);
  const side = (which, tag) => {
    const box = make('span');
    for (const pair of letters) {
      const changed = pair[0] !== pair[1], last = box.lastChild;
      if (!pair[which]) continue;
      if (last?.changed === changed) last.append(pair[which]);
      else box.append(Object.assign(make(changed ? tag : 'span', {}, pair[which]), { changed }));
    }
    return box;
  };
  return make('span', { className: 'fix' }, side(0, 'mark'), icon('arrow'), side(1, 'ins'));
}

/** Два слова клавишами, буква под буквой. */
function drawKeys(typed, fixed, play) {
  const letters = pairs(typed, fixed);
  const wide = letters.map(pair => pair.includes(' '));
  const units = wide.reduce((sum, w) => sum + (w ? 2.6 : 1) + 0.13, 0);
  const size = Math.max(20, Math.min(50, Math.floor(($('#demo').clientWidth || 650) / units)));
  for (const [which, box, look] of [[0, $('#keys-typed'), 'miss'], [1, $('#keys-fixed'), 'hit']]) {
    box.style.setProperty('--k', `${size}px`);
    box.classList.toggle('play', play && which === 1);
    box.replaceChildren(...letters.map((pair, i) => {
      const kind = pair[0] === pair[1] ? '' : pair[which] ? look : 'hole';
      const key = make('kbd', { className: `${kind}${wide[i] ? ' space' : ''}` }, pair[which].toUpperCase());
      key.style.setProperty('--i', i);
      return key;
    }));
  }
}

// ── Обзор ──────────────────────────────────────────────────────────

const EXAMPLE = { typed: 'сегдня', fixed: 'сегодня' };
let shown = '';
let fixesBefore = null;

function pauseLeft() {
  return state.pause_until ? Math.max(0, state.pause_until - Date.now()) : 0;
}

function statusOf() {
  const { on, enabled, needs, ready, flags, hotkey, hotkey_ok } = state;
  const keys = hotkey_ok ? ` Включить с клавиатуры: ${hotkeyParts(hotkey).join('+')}.` : '';
  if (needs || !ready) return ['Не работает', 'Что нужно сделать, написано выше.', 'Не работает'];
  if (enabled && !on) {
    const at = new Date(state.pause_until).toLocaleTimeString('ru', { hour: '2-digit', minute: '2-digit' });
    const left = `${Math.max(1, Math.ceil(pauseLeft() / 60000))} мин`;
    return [`Пауза, ещё ${left}`, `Исправления вернутся в ${at}.${keys}`, `Пауза, ещё ${left}`];
  }
  if (!on) return ['Выключено', `SmartKeys ничего не меняет.${keys}`, 'Выключено'];
  if (!flags.autocorrect && !flags.layout_switch) {
    return ['Исправлять нечего', 'Опечатки и раскладка выключены в разделе «Исправления».', 'Исправлять нечего'];
  }
  const what = [flags.autocorrect && 'опечатки', flags.layout_switch && 'забытую раскладку'].filter(Boolean).join(' и ');
  return ['Работает', `Исправляет ${what}, когда вы ставите пробел.`, 'Работает'];
}

function drawStatus() {
  const [title, text, short] = statusOf();
  const works = state.on && state.ready && !state.needs;
  set($('#state-title'), title);
  set($('#state-text'), text);
  set($('#side-state span'), short);
  $('#side-state').classList.toggle('on', works);
  $('#mat').classList.toggle('off', !works);
  $('#power').setAttribute('aria-checked', state.on);
  all('[data-pause]').forEach(b => b.hidden = !works);
  $('#power').hidden = Boolean(state.needs) || !state.ready;
  $('#power').title = state.hotkey_ok ? hotkeyParts(state.hotkey).join('+') : '';
  set($('#try-note'), works
    ? 'Напечатайте с ошибкой или не в той раскладке и поставьте пробел. Backspace сразу после — вернуть.'
    : 'Сейчас исправления выключены, поле их не покажет.');
}

function drawDemo() {
  const last = state.recent[0];
  const { typed, fixed } = last ?? EXAMPLE;
  const count = state.stats.typos + state.stats.layouts;
  const look = `${typed}|${fixed}|${count}`;
  if (look !== shown) {
    const play = fixesBefore !== null && count > fixesBefore;
    drawKeys(typed, fixed, play);
    shown = look;
  }
  fixesBefore = count;
  $('#demo').classList.toggle('undone', Boolean(last?.undone));
  set($('#demo-note'), !last ? 'Например, так' : last.undone
    ? `Вы вернули «${last.word}»`
    : ['Последнее исправление', appName(last.app), ago(secondsSince(last))].filter(Boolean).join(', '));
  const button = $('#demo-protect');
  button.hidden = !last || last.kept;
  if (last) {
    set(button, `Не исправлять «${last.word}»`);
    button.onclick = () => protect(last.word);
  }
}

const secondsSince = fix => (Date.now() - fix.at) / 1000;

function drawRecent() {
  const { stats, recent } = state;
  const total = stats.typos + stats.layouts;
  const parts = [
    stats.typos && many(stats.typos, 'опечатка', 'опечатки', 'опечаток'),
    stats.layouts && many(stats.layouts, 'раскладка', 'раскладки', 'раскладок'),
    stats.reverts && many(stats.reverts, 'возврат', 'возврата', 'возвратов'),
  ].filter(Boolean);
  set($('#stats'), parts.length ? `С запуска: ${parts.join(', ')}` : '');
  $('#clear-recent').hidden = !recent.length;
  set($('#recent-note'), recent.length ? 'Список живёт только в памяти и исчезнет, когда программа закроется.' : '');
  if (!recent.length) {
    $('#recent').replaceChildren(make('p', { className: 'empty' }, 'Здесь появятся слова, которые исправит SmartKeys.'));
    return;
  }
  const rows = recent.map((fix, i) => ({ ...fix, key: total - i }));
  sync($('#recent'), rows, r => r.key, r => make('div', {},
    fixText(r.typed, r.fixed),
    make('button', { className: 'link', onclick: () => protect(r.word) }, `Не исправлять «${r.word}»`),
    make('span', { className: 'meta' })),
  (row, r) => {
    row.classList.toggle('gone', r.undone);
    $('.link', row).hidden = r.kept;
    const note = r.kept ? 'больше не исправляется' : r.undone ? 'вы вернули' : '';
    set($('.meta', row), [note, appName(r.app), ago(secondsSince(r))].filter(Boolean).join(', '));
  });
}

function protect(word) {
  tell('protect_word', { word });
  toast(`«${word}» больше не исправляется`, 'Отменить', () => tell('remove_word', { word }));
}

// ── Программы ──────────────────────────────────────────────────────

const MODES = [
  ['full', 'Всё', 'Исправлять опечатки и забытую раскладку'],
  ['prose_only', 'Русский', 'Только русский текст: код, команды и английские слова не трогать'],
  ['off', 'Выкл', 'Ничего не исправлять'],
];
const KINDS = [
  ['passwords', 'Менеджеры паролей'],
  ['design', 'Графика, 3D и чертежи'],
  ['remote', 'Удалённый доступ и виртуальные машины'],
  ['game', 'Игры'],
  ['editor', 'Редакторы кода'],
  ['terminal', 'Терминалы'],
];

function choice(options, pick) {
  const box = make('div', { className: 'seg', role: 'radiogroup' });
  box.append(...options.map(([value, text, title]) =>
    make('button', { role: 'radio', title: title ?? '', 'data-value': value, onclick: () => pick(value) }, text)));
  box.addEventListener('keydown', e => {
    const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
    if (!step) return;
    e.preventDefault();
    const buttons = [...box.children];
    const next = buttons[(buttons.indexOf(document.activeElement) + step + buttons.length) % buttons.length];
    next.focus();
    next.click();
  });
  return box;
}

function choose(box, value) {
  for (const button of box.children) {
    const on = button.dataset.value === value;
    button.setAttribute('aria-checked', on);
    button.tabIndex = on ? 0 : -1;
  }
}

function picture(id) {
  const app = seen.get(id);
  if (!app?.icon) {
    const letter = appName(id).match(/[\p{L}\d]/u)?.[0] ?? '?';
    return make('span', { className: 'app-cap', 'aria-hidden': 'true' }, letter.toUpperCase());
  }
  const { size, data } = app.icon;
  const canvas = make('canvas', { className: 'app-icon', width: size, height: size, 'aria-hidden': 'true' });
  const bytes = Uint8ClampedArray.from(atob(data), c => c.charCodeAt(0));
  canvas.getContext('2d').putImageData(new ImageData(bytes, size, size), 0, 0);
  return canvas;
}

const usualMode = id => state.known.find(k => k.id === id)?.mode ?? 'full';
const modeOf = id => state.apps.find(a => a.id === id)?.mode ?? 'full';

function appRow(id) {
  return make('div', {},
    picture(id),
    make('div', { className: 'app-name' }, make('span'), make('small')),
    choice(MODES, mode => setMode(id, mode)));
}

function fillAppRow(row, id) {
  // Иконка могла прийти позже самой строки.
  const has = Boolean(seen.get(id)?.icon);
  if (has && !$('canvas', row)) row.firstChild.replaceWith(picture(id));
  set($('.app-name span', row), appName(id));
  set($('.app-name small', row), id);
  const seg = $('.seg', row);
  seg.setAttribute('aria-label', appName(id));
  choose(seg, modeOf(id));
}

const drawApps = (box, ids) => sync(box, ids, id => id, appRow, fillAppRow);

function setMode(app, mode) {
  if (modeOf(app) !== mode) tell('mode', { app, mode });
}

function drawPrograms() {
  const wanted = $('#apps-search').value.trim().toLowerCase();
  const fits = id => !wanted || id.includes(wanted) || appName(id).toLowerCase().includes(wanted);
  const byName = (a, b) => appName(a).localeCompare(appName(b), 'ru');

  // Список открытых окон отдаёт не всякая система, а где печатали последним — известно.
  const known = state.last_app && !running.includes(state.last_app) ? [state.last_app, ...running] : running;
  const open = known.filter(fits).sort(byName);
  if (open.length) drawApps($('#apps-running'), open);
  else $('#apps-running').replaceChildren(make('p', { className: 'empty' }, 'Здесь будут программы, которые вы откроете.'));
  toggleBlock('#apps-running', open.length || !wanted);
  $('#choose-app').hidden = state.os === 'linux';
  $('#apps-hint').hidden = state.os !== 'linux' || Boolean(wanted);

  const ids = new Set([...state.apps.map(a => a.id), ...state.known.map(k => k.id)]);
  const own = [...ids].filter(id => modeOf(id) !== usualMode(id));
  const ownShown = own.filter(fits).sort(byName);
  const ownBox = $('#apps-own');
  if (own.length) drawApps(ownBox, ownShown);
  else ownBox.replaceChildren(make('p', { className: 'empty' }, 'Пока ничего. Поменяйте режим у любой программы, и она появится здесь.'));
  toggleBlock('#apps-own', ownShown.length || !wanted);
  $('#reset-apps').hidden = !own.length;

  let found = open.length + ownShown.length;
  sync($('#apps-known'), KINDS, k => k[0], ([, title]) => make('details', {},
    make('summary', {}, icon('chevron'), title, make('small'), make('em')), make('div', { className: 'list' })),
  (group, [kind]) => {
    const known = state.known.filter(k => k.kind === kind);
    const list = known.map(k => k.id).filter(id => fits(id) && modeOf(id) === usualMode(id))
      .sort((a, b) => seen.has(b) - seen.has(a) || byName(a, b));
    found += list.length;
    group.hidden = !list.length;
    if (wanted && list.length) group.open = true;
    set($('small', group), String(list.length));
    set($('em', group), { off: 'Выкл', prose_only: 'Русский' }[known[0]?.mode] ?? '');
    drawApps($('.list', group), group.open ? list : []);
  });
  toggleBlock('#apps-known', all('#apps-known > :not([hidden])').length);
  $('#apps-none').hidden = found > 0;
}

/** Прячет раздел вместе с заголовком. */
function toggleBlock(box, show) {
  const node = $(box);
  node.hidden = !show;
  node.previousElementSibling.hidden = !show;
}

function askApps() {
  if (!state) return;
  ask('apps', { known: [...new Set([...state.apps, ...state.known].map(a => a.id))] });
}

function gotApps({ open, installed }) {
  [...installed, ...open].forEach(app => seen.set(app.id, app));
  running = open.map(app => app.id);
  drawPrograms();
  drawDemo();
  drawRecent();
}

function chosenApp(app) {
  seen.set(app.id, app);
  if (!running.includes(app.id)) running.push(app.id);
  if (modeOf(app.id) === 'full') tell('mode', { app: app.id, mode: 'off' });
  $('#apps-search').value = '';
  drawPrograms();
  fresh = app.id;
}
/** Только что добавленная программа: показать, где она теперь. */
let fresh = null;

function showFresh() {
  const row = fresh && $(`#apps-own > [data-key="${CSS.escape(fresh)}"]`);
  if (!row) return;
  fresh = null;
  row.scrollIntoView({ block: 'center', behavior: 'smooth' });
  row.classList.add('fresh');
  row.addEventListener('animationend', () => row.classList.remove('fresh'), { once: true });
}

// ── Словарь ────────────────────────────────────────────────────────

function chip(word, again) {
  return make('span', { className: 'chip' }, word,
    make('button', { className: 'icon', 'aria-label': `Удалить «${word}»`, title: 'Удалить', onclick: () => {
      tell('remove_word', { word });
      toast(`«${word}» удалено из словаря`, 'Вернуть', () => tell(...again(word)));
    } }, icon('cross')));
}

function drawWords() {
  const own = state.words.filter(w => w.own).map(w => w.word);
  const kept = state.words.filter(w => !w.own).map(w => w.word);
  set($('#own-count'), own.length ? String(own.length) : '');
  if (own.length) sync($('#own-words'), own, w => w, w => chip(w, word => ['add_words', { text: word }]));
  else $('#own-words').replaceChildren(make('p', { className: 'empty' }, 'Пока пусто.'));
  $('#kept-block').hidden = !kept.length;
  sync($('#kept-words'), kept, w => w, w => chip(w, word => ['protect_word', { word }]));

  const after = state.auto_whitelist_after;
  $('#returned-block').hidden = !state.returned.length;
  set($('#returned-lead'), `После ${after}-го возврата слово попадает в список «Не трогать».`);
  sync($('#returned-words'), state.returned, r => r.word, r => make('div', {},
    make('b', {}, r.word),
    make('span', { className: 'meta' }),
    make('button', { className: 'link', onclick: () => tell('protect_word', { word: r.word }) }, 'Не трогать'),
    make('button', { className: 'icon', 'aria-label': `Забыть «${r.word}»`, title: 'Забыть', onclick: () => tell('remove_word', { word: r.word }) }, icon('cross'))),
  (row, r) => set($('.meta', row), many(r.count, 'возврат', 'возврата', 'возвратов')));
}

// ── Исправления ────────────────────────────────────────────────────

const BOLDNESS = {
  careful: ['Осторожно', 'Исправляет 48 опечаток из 100, портит 1,5 верных слова из тысячи.'],
  normal: ['Обычно', 'Исправляет 60 опечаток из 100, портит 2 верных слова из тысячи.'],
  bold: ['Смело', 'Исправляет 65 опечаток из 100, портит 4 верных слова из тысячи.'],
};
const SYSTEM = { windows: 'Windows', macos: 'macOS' };

function stepper(box, name, field, unit) {
  const change = by => tell(name, { value: state[field] + by });
  box.append(
    make('button', { className: 'btn', 'aria-label': `${unit}: меньше`, onclick: () => change(-1) }, '−'),
    make('output'),
    make('button', { className: 'btn', 'aria-label': `${unit}: больше`, onclick: () => change(1) }, '+'));
  return () => {
    set($('output', box), String(state[field]));
    box.firstChild.disabled = state[field] <= 1;
    box.lastChild.disabled = state[field] >= 10;
  };
}

const boldness = choice(Object.entries(BOLDNESS).map(([value, [text]]) => [value, text]), value => tell('boldness', { value }));
boldness.setAttribute('aria-label', 'Насколько смело исправлять');
$('#boldness').append(boldness);
const drawMinLen = stepper($('#min-len'), 'min_word_len', 'min_word_len', 'Букв в слове');
const drawAfter = stepper($('#whitelist-after'), 'whitelist_after', 'auto_whitelist_after', 'Возвратов');

for (const box of all('[data-samples]')) {
  box.className = 'samples';
  box.append(...box.dataset.samples.split(', ').map(s => fixText(...s.split('→'))));
}

function drawFixes() {
  for (const button of all('[data-flag]')) {
    button.setAttribute('aria-checked', state.flags[button.dataset.flag]);
    button.closest('.row').hidden = state.unsupported.includes(button.dataset.flag);
  }
  all('[data-needs]').forEach(row => row.inert = !state.flags[row.dataset.needs]);
  set($('#switch-layout-title'), `Переключать и раскладку ${SYSTEM[state.os] ?? 'системы'}`);
  choose(boldness, state.boldness);
  set($('#boldness-text'), `${BOLDNESS[state.boldness][1]} Проверено на 119 тысячах слов.`);
  drawMinLen();
  drawAfter();
  set($('#games-text'), state.os === 'macos'
    ? 'Игры узнаются по категории, которую указал разработчик.'
    : 'Когда программа занимает весь экран. Браузеров и редакторов это не касается.');
}

// ── Общие ──────────────────────────────────────────────────────────

const MAC_KEYS = { Ctrl: '⌃', Alt: '⌥', Shift: '⇧', Win: '⌘' };
let listening = false;

function hotkeyParts(text) {
  const parts = text.split('+').map(p => p.trim()).filter(Boolean).map(p => {
    const name = { CONTROL: 'Ctrl', CTRL: 'Ctrl', ALT: 'Alt', SHIFT: 'Shift', WIN: 'Win' }[p.toUpperCase()] ?? p.toUpperCase();
    return state.os === 'macos' ? MAC_KEYS[name] ?? name : state.os === 'linux' && name === 'Win' ? 'Super' : name;
  });
  return parts;
}

function drawHotkey() {
  const { hotkey, hotkey_ok } = state;
  const button = $('#hotkey');
  button.classList.toggle('listening', listening);
  $('#hotkey-clear').hidden = listening || !hotkey;
  if (listening) {
    button.textContent = 'Нажмите сочетание…';
  } else if (hotkey) {
    button.replaceChildren(make('span', { className: 'combo' }, ...hotkeyParts(hotkey).map(k => make('kbd', {}, k))));
  } else {
    button.replaceChildren(make('span', { className: 'btn', style: 'display:grid;place-items:center' }, 'Назначить'));
  }
  set($('#hotkey-text'), listening ? 'Ctrl, Alt или Shift вместе с буквой, цифрой или F1–F12. Esc — отмена.'
    : hotkey && !hotkey_ok ? 'Это сочетание занято другой программой. Выберите другое.'
    : 'Выключает и снова включает исправления в любой программе.');
}

function listen(on) {
  listening = on;
  drawHotkey();
}

function onHotkey(e) {
  if (!listening) return;
  e.preventDefault();
  e.stopPropagation();
  if (e.code === 'Escape') return listen(false);
  const key = e.code.match(/^(?:Key([A-Z])|Digit(\d)|(F\d{1,2}))$/)?.slice(1).find(Boolean);
  const mods = [e.ctrlKey && 'Ctrl', e.altKey && 'Alt', e.shiftKey && 'Shift', e.metaKey && 'Win'].filter(Boolean);
  // Shift с буквой — это просто заглавная буква.
  if (!key || !mods.length || (mods.join() === 'Shift' && !key.startsWith('F'))) return;
  listening = false;
  tell('hotkey', { text: [...mods, key].join('+') });
}

/** Спрашивает «точно?» на месте кнопки. */
function confirmed(button, yes, action) {
  const box = button.parentNode;
  button.addEventListener('click', () => {
    const back = () => { box.replaceChildren(button); button.focus(); };
    const sure = make('button', { className: 'btn stop', onclick: () => { back(); action(); } }, yes);
    box.replaceChildren(sure, make('button', { className: 'btn', onclick: back }, 'Отмена'));
    sure.focus();
  });
}

function drawGeneral() {
  $('#autostart-row').hidden = state.autostart === null;
  $('#autostart').setAttribute('aria-checked', Boolean(state.autostart));
  set($('#autostart-title'), `Запускать вместе с ${{ windows: 'Windows', macos: 'macOS' }[state.os] ?? 'системой'}`);
  drawHotkey();
  set($('#config-path'), state.config);
  $('#config-path').title = state.config;
  set($('#about-title'), `SmartKeys ${state.version}`);
}

// ── Чего не хватает ────────────────────────────────────────────────

const NEEDS = {
  accessibility: ['SmartKeys пока не видит клавиатуру', 'Разрешите это в настройках macOS: «Конфиденциальность и безопасность» → «Универсальный доступ» (в macOS 27 — «Управление устройством и доступ к данным») → SmartKeys. Заработает сразу, без перезапуска.', 'Открыть настройки macOS'],
  input: ['SmartKeys пока не видит клавиатуру', 'Нужен доступ к устройствам ввода. Система попросит пароль администратора.', 'Дать доступ'],
  gnome_extension: ['Нужно расширение для GNOME', 'Через него SmartKeys узнаёт, в какой программе вы печатаете, и переключает раскладку.', 'Включить расширение'],
  taken: ['Клавиатуру забрала другая программа', 'Обычно это keyd, kmonad или kanata: пока такая программа работает, SmartKeys не видит нажатий. Закройте её, и исправления заработают сами.'],
  desktop: ['Этот рабочий стол пока не поддерживается', 'Подходят GNOME 45 и новее, KDE Plasma, sway и Hyprland, а в сеансе Xorg — ещё и Cinnamon, Xfce и многие другие. Сеанс выбирают при входе в систему.'],
  layer: ['Hyprland не говорит, куда идут нажатия', 'Открыта панель, которую SmartKeys не знает, например quickshell, ags или eww. Нажатия могут доставаться ей, поэтому исправлений нет. С waybar всё работает.'],
  dicts: ['Не найдены словари', 'Рядом с программой должна лежать папка dictionaries. Скачайте SmartKeys ещё раз и распакуйте архив целиком.', 'Открыть страницу загрузки'],
};
const SITE = 'https://github.com/PushkinTV/smart-keys';

function drawBanner() {
  const what = state.needs ?? (state.ready ? null : 'dicts');
  const [title, text, action] = NEEDS[what] ?? [];
  const banner = $('#banner');
  banner.hidden = !what;
  if (!what) return;
  set($('b', banner), title ?? 'SmartKeys не может работать');
  set($('p', banner), text ?? '');
  const button = $('button', banner);
  button.hidden = !action;
  set(button, action ?? '');
  button.onclick = () => what === 'dicts' ? ask('link', { url: `${SITE}/releases/latest` }) : tell('grant_access');
}

let toastTimer = 0;

function toast(text, action, run) {
  const box = $('#toast');
  set($('span', box), text);
  const button = $('button', box);
  button.textContent = action;
  button.onclick = () => { box.hidden = true; run(); };
  box.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { box.hidden = true; }, 6000);
}

// ── Связь ──────────────────────────────────────────────────────────

function render() {
  drawBanner();
  drawStatus();
  drawDemo();
  drawRecent();
  drawPrograms();
  drawWords();
  drawFixes();
  drawGeneral();
  showFresh();
}

/** Сюда приходит всё, что присылают программа и окно. */
window.receive = message => {
  if (message.type === 'state') {
    const first = !state;
    const now = Date.now();
    state = message;
    state.pause_until = message.pause_left === null ? 0 : now + message.pause_left * 1000;
    state.recent.forEach(fix => { fix.at = now - fix.ago * 1000; });
    render();
    if (first) {
      ask('ready');
      askApps();
    }
  } else if (message.type === 'apps') {
    gotApps(message);
  } else if (message.type === 'chosen') {
    chosenApp(message.app);
  }
};

function go(page) {
  all('[data-page]').forEach(s => { s.hidden = s.dataset.page !== page; });
  shown = '';
  if (state) drawDemo();
  all('[data-go]').forEach(b => b.dataset.go === page ? b.setAttribute('aria-current', 'page') : b.removeAttribute('aria-current'));
  $('main').scrollTop = 0;
  if (listening) listen(false);
  if (page === 'apps') askApps();
}

all('[data-go]').forEach(b => b.addEventListener('click', () => go(b.dataset.go)));
all('[data-pause]').forEach(b => b.addEventListener('click', () => tell('pause', { minutes: Number(b.dataset.pause) })));
all('[data-flag]').forEach(b => b.addEventListener('click', () => tell('flag', { name: b.dataset.flag, on: !state.flags[b.dataset.flag] })));
$('#power').addEventListener('click', () => tell('enable', { on: !state.on }));
$('#autostart').addEventListener('click', () => tell('autostart', { on: !state.autostart }));
$('#clear-recent').addEventListener('click', () => tell('clear_recent'));
$('#reset-apps').addEventListener('click', () => {
  const before = state.apps;
  const changed = [...new Set([...before, ...state.known].map(a => a.id))].filter(id => modeOf(id) !== usualMode(id)).map(id => ({ app: id, mode: modeOf(id) }));
  tell('reset_apps');
  toast('Режимы программ вернулись к исходным', 'Отменить', () => changed.forEach(c => tell('mode', c)));
});
$('#choose-app').addEventListener('click', () => ask('choose'));
$('#apps-search').addEventListener('input', drawPrograms);
$('#apps-known').addEventListener('toggle', drawPrograms, true);
$('#add-words').addEventListener('submit', e => {
  e.preventDefault();
  const field = $('#new-words');
  if (field.value.trim()) tell('add_words', { text: field.value });
  field.value = '';
  field.focus();
});
$('#hotkey').addEventListener('click', e => {
  // В macOS щелчок по кнопке сам фокус ей не отдаёт, а без него не видно клавиш.
  e.currentTarget.focus();
  listen(!listening);
});
$('#hotkey').addEventListener('blur', () => listening && listen(false));
$('#hotkey').addEventListener('keydown', onHotkey);
$('#hotkey-clear').addEventListener('click', () => tell('hotkey', { text: '' }));
$('#show-config').addEventListener('click', () => ask('folder'));
$('#open-site').addEventListener('click', () => ask('link', { url: SITE }));
confirmed($('#reset'), 'Да, сбросить', () => tell('reset'));
confirmed($('#quit'), 'Да, выйти', () => tell('quit'));

const field = $('#try');
field.addEventListener('focus', () => tell('try', { on: true, empty: !field.value }));
field.addEventListener('blur', () => tell('try', { on: false }));

// Меню браузера («Назад», «Обновить») в настройках ни к чему, а в полях полезно.
addEventListener('contextmenu', e => { if (!e.target.closest('input')) e.preventDefault(); });
// Пока окно было закрыто другими, могли открыться новые программы.
addEventListener('focus', askApps);
addEventListener('resize', () => {
  shown = '';
  if (state) drawDemo();
});
setInterval(() => {
  if (!state) return;
  drawStatus();
  drawDemo();
  drawRecent();
}, 20000);

go('overview');
tell('hello');
