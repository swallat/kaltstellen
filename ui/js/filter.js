// M7: search and filter chips for the programs of a profile. Pure functions
// over the state's entries, so that they can be tested without a page
// (`ui/test/filter.test.mjs`).

/** Chip groups, in the order the page shows them. `id` is what the
 * predicates below use. */
export const GROUPS = [
  { id: 'action', label: 'Action', chips: [['ignore', 'Ignore'], ['suspend', 'Freeze'], ['stop', 'Stop'], ['start', 'Start']] },
  { id: 'state', label: 'State', chips: [['running', 'Running'], ['frozen', 'Frozen'], ['not running', 'Not running']] },
  {
    id: 'marks',
    label: 'Marks',
    chips: [['failed', 'Failed'], ['warn', 'Warn list'], ['confirm', 'Needs confirmation'], ['input_hook', 'Input hook']],
  },
];

export const emptyFilter = () => ({ text: '', chips: { action: new Set(), state: new Set(), marks: new Set() } });

export function isEmpty(filter) {
  return filter.text.trim() === '' && Object.values(filter.chips).every((set) => set.size === 0);
}

/** The search words: lower case, split at white space. */
export const wordsOf = (text) => text.toLowerCase().split(/\s+/).filter(Boolean);

/** Whether the entry carries the mark `id`. `input_hook` is the field P10
 * adds; entries without it never match. */
export function hasMark(e, id) {
  const touches = e.action === 'suspend' || e.action === 'stop';
  switch (id) {
    case 'failed': return (e.errors || []).length > 0;
    case 'warn': return e.protection === 'warn';
    case 'confirm':
      return !e.confirmed && ((e.protection === 'warn' && touches) || (!!e.input_hook && e.action === 'suspend'));
    case 'input_hook': return !!e.input_hook;
    default: return false;
  }
}

/** Whether the entry is in the chip `id` of `group`. */
export function inChip(e, group, id) {
  if (group === 'action') return e.action === id;
  if (group === 'state') return (e.state || 'not running') === id;
  return hasMark(e, id);
}

/** The words of an entry's line: name, configured path, description (else
 * product) and the verified publisher (what the row shows). `about` is the
 * M2 answer or `null`/pending, which leaves name and path only. */
export function haystack(e, about) {
  const parts = [e.exe, e.path || ''];
  if (about && !about.pending) {
    parts.push(about.description || about.product || '');
    if (about.signature === 'valid') parts.push(about.publisher || '');
  }
  return parts.join('\n').toLowerCase();
}

/** Whether `e` passes the chips: OR inside a group, AND between groups. */
export function passesChips(e, filter) {
  return Object.entries(filter.chips).every(([group, set]) => set.size === 0 || [...set].some((id) => inChip(e, group, id)));
}

/** Whether `e` passes the whole filter. Every word must be found, in any
 * field and any order. */
export function matches(e, filter, about) {
  if (!passesChips(e, filter)) return false;
  const words = wordsOf(filter.text);
  if (words.length === 0) return true;
  const text = haystack(e, about);
  return words.every((w) => text.includes(w));
}

export const filterEntries = (entries, filter, aboutOf) => entries.filter((e) => matches(e, filter, aboutOf(e)));

/** How many entries of the whole profile each chip would match, by
 * `group:id`. */
export function chipCounts(entries) {
  const counts = new Map();
  for (const group of GROUPS) {
    for (const [id] of group.chips) counts.set(`${group.id}:${id}`, entries.filter((e) => inChip(e, group.id, id)).length);
  }
  return counts;
}

/** The chips to show: `Input hook` only once entries carry the P10 field. */
export function visibleChips(group, entries) {
  return group.chips.filter(([id]) => id !== 'input_hook' || entries.some((e) => e.input_hook !== undefined));
}

/** Keys of `selected` that are among `shown` (a filter change drops the rest). */
export const keepShown = (selected, shown) => new Set([...selected].filter((k) => shown.has(k)));
