// Trash browser E2E tests. Run against an isolated account:
// RC_BASE_URL=http://127.0.0.1:8082 RC_USER=webqa RC_PASS='...' node trash-e2e.mjs

import assert from 'node:assert/strict';
import {
  BASE_URL,
  USER,
  AUTH,
  RUN_ID,
  launchBrowser,
  login,
  request,
  putFile,
  cleanupTestRoot,
} from './crud-e2e.mjs';

const browser = await launchBrowser();
const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
const page = await context.newPage();
const pageErrors = [];
page.on('pageerror', (error) => pageErrors.push(error.message));
const root = `webqa_trash_${RUN_ID}`;
const names = {
  restore: `restore_#_%_${RUN_ID}.txt`,
  singleDelete: `single_delete_${RUN_ID}.txt`,
  bulkRestoreA: `bulk_restore_a_${RUN_ID}.txt`,
  bulkRestoreB: `bulk_restore_b_${RUN_ID}.txt`,
  bulkDeleteA: `bulk_delete_a_${RUN_ID}.txt`,
  bulkDeleteB: `bulk_delete_b_${RUN_ID}.txt`,
  external: `external_${RUN_ID}.txt`,
};
const folderName = `restore_folder_${RUN_ID}`;
const deleteFolderName = `delete_folder_${RUN_ID}`;
const folderChild = 'child.txt';

function trashRow(name) {
  return page.getByTestId(name);
}

async function openTrash() {
  await page.evaluate(() => { window.location.hash = '#/trash'; });
  // The section title is in the Topbar, not inside main. Wait for the Trash
  // toolbar instead of looking for a non-existent main > Trash element.
  await page.locator('main').getByRole('button', { name: 'Empty trash', exact: true }).waitFor({ timeout: 15000 });
}

async function deleteToTrash(path) {
  const response = await request(page, 'DELETE', path);
  assert.equal(response.status(), 204, `DELETE ${path} failed`);
}

async function selectRow(name) {
  await trashRow(name).click({ modifiers: ['Control'] });
}

async function waitTrashResponse(method, count = 1) {
  const responses = [];
  const listener = (response) => {
    if (response.request().method() === method && response.url().includes('/trashbin/')) responses.push(response);
  };
  page.on('response', listener);
  const deadline = Date.now() + 15000;
  while (responses.length < count && Date.now() < deadline) await page.waitForTimeout(100);
  page.off('response', listener);
  assert.equal(responses.length, count, `Expected ${count} ${method} Trash responses, got ${responses.length}`);
  return responses;
}

try {
  await login(page, { silentWs: false });
  assert.equal((await request(page, 'MKCOL', root)).status(), 201);
  for (const name of Object.values(names)) await putFile(page, `${root}/${name}`, `content:${name}`);
  assert.equal((await request(page, 'MKCOL', `${root}/${folderName}`)).status(), 201);
  await putFile(page, `${root}/${folderName}/${folderChild}`, 'folder child');
  assert.equal((await request(page, 'MKCOL', `${root}/${deleteFolderName}`)).status(), 201);
  await putFile(page, `${root}/${deleteFolderName}/${folderChild}`, 'delete folder child');
  for (const name of Object.values(names)) await deleteToTrash(`${root}/${name}`);
  await deleteToTrash(`${root}/${folderName}`);
  await deleteToTrash(`${root}/${deleteFolderName}`);

  await openTrash();
  for (const name of Object.values(names)) await page.getByText(name, { exact: true }).first().waitFor({ timeout: 15000 });
  await page.getByText(folderName, { exact: true }).first().waitFor({ timeout: 15000 });
  await page.getByText(deleteFolderName, { exact: true }).first().waitFor({ timeout: 15000 });
  await page.locator('main').locator('.sticky').getByRole('button', { name: 'Original path', exact: true }).waitFor();
  await page.locator('main').locator('.sticky').getByRole('button', { name: 'Deleted', exact: true }).waitFor();
  await page.getByText(`/${root}/${names.restore}`, { exact: true }).waitFor();
  const trashSummary = await page.locator('aside').last().innerText();
  assert.ok(trashSummary.includes('Entries') && trashSummary.includes('Files') && trashSummary.includes('Folders') && trashSummary.includes('Total size'));
  assert.equal(await page.locator('main').getByRole('button', { name: 'Empty trash', exact: true }).count(), 1);
  await page.locator('main').locator('.filter-menu-wrap > button').click();
  await page.locator('main').locator('.filter-menu-wrap').getByRole('button', { name: 'Images', exact: true }).click();
  await page.locator('main').getByText('No entries match the filters', { exact: true }).waitFor();
  await page.locator('main').locator('.filter-menu-wrap > button').click();
  await page.locator('main').locator('.filter-menu-wrap').getByRole('button', { name: 'All types', exact: true }).click();
  await page.locator('main').locator('.sort-menu-wrap > button').click();
  await page.locator('main').locator('.sort-menu-wrap').getByRole('button', { name: 'Original path', exact: true }).click();
  await page.locator('main').locator('.sort-menu-wrap > button').click();
  await page.locator('main').locator('.sort-menu-wrap').getByRole('button', { name: 'Deleted', exact: true }).click();

  // The same list/grid switch as All files is available in Trash.
  await page.getByTitle('Grid view').click();
  await trashRow(names.restore).waitFor({ state: 'visible' });
  await page.getByTitle('List view').click();
  await trashRow(names.restore).waitFor({ state: 'visible' });

  // The right panel restores a folder and preserves its children.
  await trashRow(folderName).click();
  const inspectorText = await page.locator('aside').last().innerText();
  assert.ok(inspectorText.indexOf('Restore') < inspectorText.indexOf('Type'));
  assert.ok(inspectorText.indexOf('Type') < inspectorText.indexOf('Permanent delete'));
  assert.ok(inspectorText.indexOf('Permanent delete') < inspectorText.indexOf('Empty trash'));
  const folderRestoreResponsePromise = page.waitForResponse((response) =>
    response.request().method() === 'MOVE' && response.url().includes('/trashbin/'),
  );
  await page.locator('aside').last().getByRole('button', { name: 'Restore', exact: true }).click();
  assert.equal((await folderRestoreResponsePromise).status(), 201);
  await trashRow(folderName).waitFor({ state: 'detached', timeout: 15000 });
  assert.equal((await request(page, 'GET', `${root}/${folderName}/${folderChild}`)).status(), 200);

  // Permanent delete works for a folder, including its children.
  await trashRow(deleteFolderName).click();
  const folderDeleteResponsePromise = page.waitForResponse((response) =>
    response.request().method() === 'DELETE' && response.url().includes('/trashbin/'),
  );
  await page.locator('aside').last().getByRole('button', { name: 'Permanent delete', exact: true }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'Permanent delete', exact: true }).click();
  assert.equal((await folderDeleteResponsePromise).status(), 204);
  await trashRow(deleteFolderName).waitFor({ state: 'detached', timeout: 15000 });

  // Single restore through the context menu, including URL-sensitive name.
  const restoreResponsePromise = page.waitForResponse((response) =>
    response.request().method() === 'MOVE' && response.url().includes('/trashbin/'),
  );
  await trashRow(names.restore).click({ button: 'right' });
  await page.locator('div.fixed.w-48').getByRole('button', { name: 'Restore', exact: true }).click();
  const restoreResponse = await restoreResponsePromise;
  assert.equal(restoreResponse.status(), 201);
  const moveRequest = restoreResponse.request();
  assert.equal(moveRequest.headers()['overwrite'], 'F');
  assert.ok(moveRequest.headers()['destination'].startsWith(`${BASE_URL}/remote.php/dav/files/${USER}/`));
  await trashRow(names.restore).waitFor({ state: 'detached', timeout: 15000 });
  assert.equal((await request(page, 'GET', `${root}/${names.restore}`)).status(), 200);

  // Permanent delete has a non-destructive Cancel path and a confirmed DELETE.
  await trashRow(names.singleDelete).click({ button: 'right' });
  await page.locator('div.fixed.w-48').getByRole('button', { name: 'Permanent delete', exact: true }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'Cancel', exact: true }).click();
  await trashRow(names.singleDelete).waitFor({ state: 'visible' });

  const delayDelete = async (route) => {
    if (route.request().method() === 'DELETE') await new Promise((resolve) => setTimeout(resolve, 500));
    await route.continue();
  };
  await page.route('**/trashbin/**', delayDelete);
  const singleDeleteResponsePromise = page.waitForResponse((response) =>
    response.request().method() === 'DELETE' && response.url().includes('/trashbin/'),
  );
  await trashRow(names.singleDelete).click({ button: 'right' });
  await page.locator('div.fixed.w-48').getByRole('button', { name: 'Permanent delete', exact: true }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'Permanent delete', exact: true }).click();
  await page.getByRole('progressbar').waitFor({ state: 'visible', timeout: 5000 });
  assert.equal((await singleDeleteResponsePromise).status(), 204);
  await trashRow(names.singleDelete).waitFor({ state: 'detached', timeout: 15000 });
  await page.unroute('**/trashbin/**', delayDelete);

  // Bulk restore uses the existing single-entry MOVE contract.
  await selectRow(names.bulkRestoreA);
  await selectRow(names.bulkRestoreB);
  assert.equal(await page.locator('main').getByRole('button', { name: 'Empty trash', exact: true }).count(), 0);
  assert.equal(await page.locator('main').getByRole('button', { name: 'Permanent delete', exact: true }).count(), 0);
  const bulkRestoreResponses = waitTrashResponse('MOVE', 2);
  await page.locator('main').getByRole('button', { name: 'Restore', exact: true }).click();
  await bulkRestoreResponses;
  await trashRow(names.bulkRestoreA).waitFor({ state: 'detached', timeout: 15000 });
  await trashRow(names.bulkRestoreB).waitFor({ state: 'detached', timeout: 15000 });
  assert.equal((await request(page, 'GET', `${root}/${names.bulkRestoreA}`)).status(), 200);
  assert.equal((await request(page, 'GET', `${root}/${names.bulkRestoreB}`)).status(), 200);

  // Bulk permanent delete also reports completion only after both requests.
  await selectRow(names.bulkDeleteA);
  await selectRow(names.bulkDeleteB);
  assert.equal(await page.locator('main').locator('.rc-sel-badge').innerText(), '2 selected');
  const bulkDeleteResponses = waitTrashResponse('DELETE', 2);
  await page.locator('main').getByTitle('More actions').click();
  await page.locator('main').getByRole('button', { name: 'Permanent delete', exact: true }).click();
  assert.ok((await page.getByRole('dialog').innerText()).includes('2 selected'));
  await page.getByRole('dialog').getByRole('button', { name: 'Permanent delete', exact: true }).click();
  await bulkDeleteResponses;
  await trashRow(names.bulkDeleteA).waitFor({ state: 'detached', timeout: 15000 });
  await trashRow(names.bulkDeleteB).waitFor({ state: 'detached', timeout: 15000 });

  // External DAV changes are picked up by the live Trash view.
  await putFile(page, `${root}/${names.external}`, 'external');
  await deleteToTrash(`${root}/${names.external}`);
  await page.getByText(names.external, { exact: true }).first().waitFor({ timeout: 15000 });

  // Empty trash Cancel changes nothing; Confirm empties the collection.
  await page.locator('main').getByRole('button', { name: 'Empty trash', exact: true }).first().click();
  await page.getByRole('dialog').getByRole('button', { name: 'Cancel', exact: true }).click();
  await page.getByText(names.external, { exact: true }).first().waitFor({ state: 'visible' });
  const emptyResponsePromise = page.waitForResponse((response) =>
    response.request().method() === 'DELETE' && /\/trash\/?$/.test(new URL(response.url()).pathname),
  );
  await page.locator('main').getByRole('button', { name: 'Empty trash', exact: true }).first().click();
  await page.getByRole('dialog').getByRole('button', { name: 'Empty trash', exact: true }).click();
  assert.equal((await emptyResponsePromise).status(), 204);
  await page.locator('main').getByText('Trash is empty', { exact: true }).waitFor({ timeout: 15000 });

  assert.deepEqual(pageErrors, [], `Browser errors: ${pageErrors.join('; ')}`);
  console.log('PASS: Trash list/grid, metadata, restore, permanent delete, bulk operations, external refresh, and confirmations');
} finally {
  await cleanupTestRoot(page, root).catch((error) => console.error(`Cleanup failed: ${error.message}`));
  await context.close();
  await browser.close();
}
