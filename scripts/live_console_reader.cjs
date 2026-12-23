// Читатель для live_console_test.py: какими кусками терминал отдал ввод и что вышло в
// строке. Сам тормозить не должен, поэтому пишет файл не дожидаясь диска. stalls —
// сколько раз он всё же замирал: тогда куски слипаются не по вине SmartKeys.
const fs = require('fs'), out = process.argv[2];
const line = [], chunks = [];
let stalls = 0, seen = Date.now(), dirty = false, writing = false;
setInterval(() => { const now = Date.now(); if (now - seen > 25) stalls++; seen = now; }, 4);
setInterval(async () => {
  if (!dirty || writing) return;
  dirty = false; writing = true;
  try {
    await fs.promises.writeFile(`${out}.tmp`, JSON.stringify({ line: line.join(''), chunks, stalls }));
    await fs.promises.rename(`${out}.tmp`, out);
  } catch { dirty = true; }
  writing = false;
}, 60);
process.stdin.setRawMode(true); process.stdin.setEncoding('utf8'); process.stdin.resume();
process.stdout.write('жду ввод\n');
process.stdin.on('data', chunk => {
  chunks.push(chunk);
  let echo = '';
  for (const c of chunk) {
    if (c === '\x7f' || c === '\b') { line.pop(); echo += '\b \b'; }
    else if (c === '\x03') process.exit();
    else { line.push(c); echo += c === '\r' ? '\n' : c; }
  }
  process.stdout.write(echo); dirty = true;
});
