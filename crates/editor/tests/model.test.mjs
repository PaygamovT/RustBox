// Run with node --test crates/editor/tests/model.test.mjs (Node 22+).
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { findFreeSlot, minSize, resolveFeedIds, placeLabel, placeValue } from '../assets/model.js';

test('quota providers and catalogue defaults follow the Rust feed protocol', () => {
  const def = {
    feeds: ['quotas:{providers}|{status}'],
    options: [{ key: 'providers', default: ['claude', 'codex'] }, { key: 'status', default: true }],
  };
  assert.deepEqual(resolveFeedIds(def, {}), ['quotas:claude,codex|true']);
  assert.deepEqual(resolveFeedIds(def, { providers: [' codex ', '', 42, 'claude'], status: false }),
    ['quotas:codex,claude|false']);
  for (const providers of [null, [], ['', ' ']]) assert.deepEqual(resolveFeedIds(def, { providers }), []);
});

test('placement shrinks only the dimension that is blocked', () => {
  const grid = { cols: 6, rows: 4 };
  const withWidget = (w, h) => ({ widgets: [{ id: 'w1', x: 0, y: 0, w, h }] });
  assert.deepEqual(findFreeSlot(withWidget(4, 4), grid, 4, 4), { x: 4, y: 0, w: 2, h: 4 });
  assert.deepEqual(findFreeSlot(withWidget(6, 3), grid, 4, 4), { x: 0, y: 3, w: 4, h: 1 });
  assert.equal(findFreeSlot(withWidget(6, 3), grid, 4, 4, 2, 2), null);
  assert.equal(findFreeSlot({ widgets: [] }, grid, 8, 5, 7, 1), null);
});

test('all quota card types fit a four-cell opening', () => {
  const catalogue = JSON.parse(readFileSync(new URL('../../protocol/catalogue/ai-code.json', import.meta.url), 'utf8'));
  const grid = { cols: 2, rows: 2 };
  for (const type of ['quotas', 'codexbar', 'codex-quota', 'claude-quota']) {
    const def = catalogue.find(item => item.type === type);
    assert.ok(def, type);
    const min = minSize(def);
    assert.deepEqual(min, { w: 2, h: 2 }, type);
    assert.deepEqual(findFreeSlot({ widgets: [] }, grid, def.w, def.h, min.w, min.h), { x: 0, y: 0, w: 2, h: 2 });
  }
});

test('a found city becomes `<label>@<lat>,<lon>` and shows only its label', () => {
  const v = placeValue({ name: 'Пусан', region: 'Busan', country: 'Республика Корея', lat: 35.101681, lon: 129.03004 });
  assert.equal(v, 'Пусан, Busan, Республика Корея@35.1017,129.03');
  assert.equal(placeLabel(v), 'Пусан, Busan, Республика Корея');
  assert.equal(placeValue({ name: 'Seoul', region: 'Seoul', country: null, lat: 37.5, lon: 127 }), 'Seoul@37.5,127');
  for (const plain of ['Busan', '35.1,129.03', '']) assert.equal(placeLabel(plain), plain);
  assert.equal(placeLabel(undefined), '');
});
