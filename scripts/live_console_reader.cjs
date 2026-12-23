// Читатель для live_console_test.py: какими кусками терминал отдал ввод и что вышло в
// строке. Если он сам замер, куски слипаются не по вине SmartKeys — такие он помечает.
// Появился файл — читатель готов.
const fs = require('fs'), out = process.argv[2];
const line = [], chunks = [];
let seen = Date.now(), stalled = 0, dirty = true, writing = false;
setInterval(() => { const now = Date.now(); if (now - seen > 20) stalled = now; seen = now; }, 4);
process.stdin.setRawMode(true); process.stdin.setEncoding('utf8'); process.stdin.resume();
process.stdout.write('жду ввод\n');
process.stdin.on('data', text => {
  const now = Date.now();
  chunks.push({ text, late: now - seen > 20 || now - stalled < 10 });
  let echo = '';
  for (const c of text) {
    if (c === '\x7f' || c === '\b') { line.pop(); echo += '\b \b'; }
    else if (c === '\x03') process.exit();
    else { line.push(c); echo += c === '\r' ? '\n' : c; }
  }
  process.stdout.write(echo); dirty = true;
});
// Диска не ждёт: пока файл пишется, ввод читается дальше.
setInterval(async () => {
  if (!dirty || writing) return;
  dirty = false; writing = true;
  try {
    await fs.promises.writeFile(`${out}.tmp`, JSON.stringify({ line: line.join(''), chunks }));
    await fs.promises.rename(`${out}.tmp`, out);
  } catch { dirty = true; }
  writing = false;
}, 60);
