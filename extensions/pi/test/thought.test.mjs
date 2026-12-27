import assert from 'node:assert/strict';
import { test } from 'node:test';
import { ThoughtLine } from '../thought.mjs';

test('streams headings, multi-sentence paragraphs, and stable fallback while skipping fences', () => {
  const thought = new ThoughtLine();
  assert.equal(thought.push('Checking the '), null);
  assert.equal(thought.push('reducer.'), 'Checking the reducer.');
  assert.equal(thought.push(' Still looking at more details.\n```md\n**Not a heading**\n```\n'), 'Checking the reducer. Still looking at more details.');
  assert.equal(thought.push('**Inspecting `session.mjs`**\nNext paragraph'), 'Inspecting session.mjs');
  assert.equal(thought.push('\n**Updating [the tests](file:///a.mjs)**\n'), 'Updating the tests');
  assert.equal(thought.push('Now checking the replay path.'), 'Now checking the replay path.');
  thought.clear();
  assert.equal(thought.push('**Inspecting `session.mjs`**'), 'Inspecting session.mjs');
  thought.clear();
  const long = 'inspecting the live status replay path across the worker and gateway without any sentence punctuation yet';
  const fallback = thought.push(long);
  assert.ok(fallback?.endsWith('…'));
  assert.equal(thought.push(' and more words keep coming'), null);
  assert.equal(thought.push(' until it ends.'), `${long} and more words keep coming until it ends.`);
});

test('matches Rust on digit-ending sentences, surrogate pairs, length-80 fallback, blank bold, and emphasis', () => {
  const thought = new ThoughtLine();
  assert.equal(thought.push('Checked issue 123.'), 'Checked issue 123.');
  assert.equal(thought.push(' Returns 404.'), 'Checked issue 123. Returns 404.');

  thought.clear();
  assert.equal(thought.push('1. First'), null);
  assert.equal(thought.push(' step.'), '1. First step.');

  thought.clear();
  const exact80 = `${'a'.repeat(40)} ${'b'.repeat(39)}`;
  const at80 = thought.push(exact80);
  assert.ok(at80?.endsWith('…'));
  assert.equal(thought.push('c'), null);

  thought.clear();
  const emoji = thought.push(`${'a'.repeat(78)}😀b`);
  assert.ok(emoji?.endsWith('…'));
  assert.equal(/[\uD800-\uDFFF]/.test(emoji.replace(/😀/g, '')), false);

  thought.clear();
  assert.equal(thought.push('**Heading**\n'), 'Heading');
  assert.equal(thought.push(`**   **\n${'word '.repeat(20)}`), null);

  thought.clear();
  assert.equal(thought.push('`**foo**` bar.'), '**foo** bar.');
});
