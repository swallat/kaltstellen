// T35, T36: the filter of the programs table (M7). Run: node --test ui/test/filter.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';
import { emptyFilter, matches, filterEntries, chipCounts, keepShown, visibleChips, GROUPS } from '../js/filter.js';

const e = (exe, extra = {}) => ({ exe, path: null, action: 'ignore', protection: 'none', confirmed: false, errors: [], state: 'running', ...extra });
const entries = [
  e('dropbox.exe', { action: 'suspend', path: 'C:\\Program Files\\Dropbox\\dropbox.exe', state: 'frozen' }),
  e('onedrive.exe', { action: 'suspend' }),
  e('anydesk.exe', { action: 'stop', protection: 'warn', state: 'not running' }),
  e('tracker.exe', { action: 'start', errors: [{ code: 'KS110' }], state: 'not running' }),
  e('code.exe', { action: 'suspend', protection: 'warn', confirmed: true }),
];
const about = { 'onedrive.exe': { description: 'Cloud sync', signature: 'valid', publisher: 'Microsoft Corporation' }, 'dropbox.exe': { pending: true, description: 'hidden' } };
const aboutOf = (x) => about[x.exe] || null;
const names = (filter) => filterEntries(entries, filter, aboutOf).map((x) => x.exe);
const withChips = (text, chips) => {
  const f = emptyFilter();
  f.text = text;
  for (const [g, ids] of Object.entries(chips)) ids.forEach((id) => f.chips[g].add(id));
  return f;
};

test('T35: no filter shows everything', () => {
  assert.equal(names(emptyFilter()).length, 5);
});

test('T35: chips are OR inside a group and AND between groups', () => {
  assert.deepEqual(names(withChips('', { action: ['stop', 'start'] })), ['anydesk.exe', 'tracker.exe']);
  assert.deepEqual(names(withChips('', { action: ['suspend'], state: ['frozen'] })), ['dropbox.exe']);
  assert.deepEqual(names(withChips('', { action: ['suspend', 'stop'], marks: ['warn'] })), ['anydesk.exe', 'code.exe']);
  assert.deepEqual(names(withChips('', { marks: ['failed'] })), ['tracker.exe']);
  // A warn-list program with Freeze or Stop needs confirmation until it is confirmed.
  assert.deepEqual(names(withChips('', { marks: ['confirm'] })), ['anydesk.exe']);
});

test('T35: several words must all match, in any order and field, case ignored', () => {
  assert.deepEqual(names(withChips('SYNC', {})), ['onedrive.exe']);
  assert.deepEqual(names(withChips('microsoft drive', {})), ['onedrive.exe']);
  assert.deepEqual(names(withChips('drive microsoft cloud', {})), ['onedrive.exe']);
  assert.deepEqual(names(withChips('program files dropbox', {})), ['dropbox.exe']);
});

test('T35: unknown or pending program information matches on name and path only', () => {
  assert.deepEqual(names(withChips('hidden', {})), []);
  assert.deepEqual(names(withChips('microsoft', { action: ['stop'] })), []);
});

test('T35: text combines with the chips; an empty result is empty', () => {
  assert.deepEqual(names(withChips('drive', { action: ['suspend'] })), ['onedrive.exe']);
  assert.deepEqual(names(withChips('drive', { action: ['stop'] })), []);
  assert.equal(matches(entries[0], withChips('zzz', {}), null), false);
});

test('T35: counts are over the whole profile; Input hook only with the P10 field', () => {
  const counts = chipCounts(entries);
  assert.equal(counts.get('action:suspend'), 3);
  assert.equal(counts.get('state:not running'), 2);
  assert.equal(counts.get('marks:warn'), 2);
  const marks = GROUPS.find((g) => g.id === 'marks');
  assert.ok(!visibleChips(marks, entries).some(([id]) => id === 'input_hook'));
  const hooked = [...entries, e('copilot.exe', { input_hook: true, action: 'suspend' })];
  assert.ok(visibleChips(marks, hooked).some(([id]) => id === 'input_hook'));
  assert.deepEqual(filterEntries(hooked, withChips('', { marks: ['input_hook'] }), () => null).map((x) => x.exe), ['copilot.exe']);
  assert.deepEqual(filterEntries(hooked, withChips('', { marks: ['confirm'] }), () => null).map((x) => x.exe), ['anydesk.exe', 'copilot.exe']);
});

test('T36: a filter change drops hidden rows from the selection', () => {
  const selected = new Set(['a', 'b', 'c']);
  assert.deepEqual([...keepShown(selected, new Set(['b', 'c', 'd']))], ['b', 'c']);
  assert.deepEqual([...keepShown(selected, new Set())], []);
});
