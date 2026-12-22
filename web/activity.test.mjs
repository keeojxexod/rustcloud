import test from 'node:test';
import assert from 'node:assert/strict';
import { activityDay, activityTime, activityText, groupActivityByDay } from './src/lib/activity.js';

test('activity rows are grouped by local day and show local time', () => {
  const first = { datetime: new Date(2026, 11, 22, 9, 5).toISOString() };
  const second = { datetime: new Date(2026, 11, 22, 18, 30).toISOString() };
  const third = { datetime: new Date(2026, 11, 21, 23, 45).toISOString() };
  const groups = groupActivityByDay([first, second, third]);

  assert.equal(groups.length, 2);
  assert.equal(groups[0].day, '2026-12-22');
  assert.equal(groups[0].items.length, 2);
  assert.equal(groups[1].day, '2026-12-21');
  assert.equal(activityTime(first.datetime), '09:05');
  assert.equal(activityDay(third.datetime), '2026-12-21');
});

test('activity text omits unchanged filenames and keeps rename details', () => {
  assert.equal(activityText({ type: 'file_changed', subject: 'You changed file' }), 'changed file');
  assert.equal(
    activityText({ type: 'file_restored_version', subject: 'You restored old-name.txt to an earlier version' }),
    'restored earlier version',
  );
  assert.equal(
    activityText({ type: 'file_renamed', subject: 'You renamed old-name.txt to new-name.txt' }),
    'renamed old-name.txt → new-name.txt',
  );
  assert.equal(activityText({ type: 'file_shared', subject: 'alice shared note.txt with you' }), 'shared file with you');
});

test('invalid activity dates have safe fallbacks', () => {
  assert.equal(activityDay('not-a-date'), 'Unknown date');
  assert.equal(activityTime('not-a-date'), '—');
  assert.equal(activityText({ type: 'unknown', subject: 'You did something' }), 'did something');
});
