import test from 'node:test';
import assert from 'node:assert/strict';
import {
  assertSafeTrashEntryName,
  assertSafeUserPath,
  originalLocationToPath,
  trashEntryNameFromHref,
  trashRestoreDestination,
  trashEntryUrl,
} from './src/lib/api.js';

test('Trash entry names allow URL-sensitive characters but not traversal', () => {
  for (const name of ['file.txt', 'файл #% .txt', 'name.d1700000000']) {
    assert.equal(assertSafeTrashEntryName(name), name);
  }
  for (const name of ['', '.', '..', '../escape', 'a/b', 'a\\b', 'a\0b', '%2e%2e%2fescape', '%2Fescape']) {
    assert.throws(() => assertSafeTrashEntryName(name));
  }
});

test('Trash href parser accepts only direct children of the authenticated user collection', () => {
  const user = 'demo';
  assert.equal(
    trashEntryNameFromHref('/remote.php/dav/trashbin/demo/trash/file%20%23%25.d1700000000', user),
    'file #%.d1700000000',
  );
  assert.equal(trashEntryNameFromHref('/remote.php/dav/trashbin/demo/trash/folder.d1/', user), 'folder.d1');
  for (const href of [
    '/remote.php/dav/trashbin/demo/trash/',
    '/remote.php/dav/trashbin/demo/trash/a/b',
    '/remote.php/dav/trashbin/demo/trash/%2e%2e%2fescape',
    '/remote.php/dav/trashbin/other/trash/file.d1',
    '/remote.php/dav/files/demo/file.d1',
  ]) {
    assert.equal(trashEntryNameFromHref(href, user), null, href);
  }
});

test('Original locations are converted to safe user-relative paths', () => {
  assert.equal(originalLocationToPath('C:\\srv\\data\\demo\\folder\\file.txt', 'demo'), 'folder/file.txt');
  assert.equal(originalLocationToPath('/remote.php/dav/files/demo/folder/file.txt', 'demo'), 'folder/file.txt');
  assert.equal(originalLocationToPath('/folder/file.txt', 'demo'), 'folder/file.txt');
  assert.equal(originalLocationToPath('../outside.txt', 'demo'), null);
  assert.equal(originalLocationToPath('C:\\outside.txt', 'demo'), null);
  assert.equal(originalLocationToPath('/../../outside.txt', 'demo'), null);
});

test('User paths and restore destinations cannot escape the DAV root', () => {
  assert.equal(assertSafeUserPath('folder/file.txt'), 'folder/file.txt');
  for (const path of ['', '/absolute.txt', '../escape.txt', 'folder/../escape.txt', 'folder\\escape.txt', '.rustcloud/trashbin/x', 'folder/%2e%2e/escape.txt']) {
    assert.throws(() => assertSafeUserPath(path), path);
  }

  const item = {
    path: 'file.txt.d1700000000',
    originalPath: 'folder/#_%/файл.txt',
  };
  const result = trashRestoreDestination('demo', item, 'http://127.0.0.1:8082');
  assert.equal(result.entryName, item.path);
  assert.ok(result.destination.startsWith('http://127.0.0.1:8082/remote.php/dav/files/demo/'));
  assert.ok(result.destination.includes('folder/%23_%25/%D1%84%D0%B0%D0%B9%D0%BB.txt'));
  assert.equal(trashEntryUrl('demo', item.path), '/remote.php/dav/trashbin/demo/trash/file.txt.d1700000000');
  assert.throws(() => trashRestoreDestination('demo', { ...item, path: '../escape' }, 'http://127.0.0.1:8082'));
  assert.throws(() => trashRestoreDestination('demo', { ...item, originalPath: '../escape' }, 'http://127.0.0.1:8082'));
});
