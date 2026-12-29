const assert = require('node:assert/strict');
const vm = require('node:vm');
const { Blob, File } = require('node:buffer');
const source = require('node:fs').readFileSync(__dirname + '/../src/paste.js', 'utf8');

async function run() {
  const answers = [], writes = [], events = [];
  const globals = {
    Blob, File, document: { activeElement: { dispatchEvent(e) { events.push(e); } } },
    ClipboardItem: class { constructor(data) { this.data = data; } },
    ClipboardEvent: class { constructor(type, init) { this.type = type; Object.assign(this, init); } },
    DataTransfer: class { items = { add: file => this.file = file }; },
    navigator: { clipboard: { async write(items) { writes.push(Array.from(items)[0].data); } } },
  };
  const install = () => vm.runInNewContext(source, globals)(s => answers.push(s));
  const paste = install();
  globals.navigator.clipboard.write = async () => { throw Error('refused'); };
  await paste('7', 'hello', '<b>hello</b>', null, false);
  assert.deepEqual(answers, ['7']);
  assert.equal(await writes[0]['text/plain'].text(), 'hello');
  assert.equal(await writes[0]['text/html'].text(), '<b>hello</b>');
  const png = new Uint8Array([1,2,3]).buffer;
  await paste('8', '', '', png, false);
  assert.equal(writes[1]['image/png'].size, 3);
  await install()('9', '', '', png, false);
  delete globals.navigator.clipboard;
  const insecure = install();
  await insecure('10', 'text', '', null, false);
  globals.navigator.clipboard = { write() { throw Error('page hook'); } };
  let leaked = false;
  globals.Clipboard = class { write() { leaked = true; } };
  await insecure('11', 'private', '', null, false);
  assert.equal(leaked, false);
  assert.deepEqual(answers, ['7','8','!9','!10','!11']);
  assert.equal(events.length, 0);
  await paste('9', '', '', png, true);
  assert.equal(events[0].type, 'paste');
  assert.equal(events[0].clipboardData.file.type, 'image/png');
  assert.equal(events[0].clipboardData.file.size, 3);
  assert.equal(answers.length, 5);
}
run().catch(error => { console.error(error); process.exitCode = 1; });
