// Public link (/s/{token}) browser and API coverage.
// Run from web/ with an isolated server on port 8081:
//   RC_PASS=testpass node public-share-e2e.mjs
// Optional: RC_BASE_URL, RC_USER, RC_CHROME_PATH, RC_BROWSER_CHANNEL, RC_ONLY.
// This suite intentionally does not repeat password, expiry, hideDownload,
// share-deletion, ordinary CRUD, Trash, or version-panel scenarios.

import assert from 'node:assert/strict';
import { chromium } from 'playwright';

const BASE_URL = (process.env.RC_BASE_URL || 'http://127.0.0.1:8081').replace(/\/$/, '');
const USER = process.env.RC_USER || 'demo';
const PASS = process.env.RC_PASS || '';
const RUN_ID = `${Date.now()}_${Math.random().toString(36).slice(2, 8)}`;
const ROOT = `public_share_${RUN_ID}`;
const AUTH = `Basic ${Buffer.from(`${USER}:${PASS}`, 'utf8').toString('base64')}`;
const results = [];
const shares = {};
let fixtureContext;

if (!PASS) {
  console.error('Set RC_PASS to the test user password before running this suite.');
  process.exit(2);
}

// Never create or delete fixtures on the live/development servers by accident.
const basePort = new URL(BASE_URL).port;
if (['8080', '8082'].includes(basePort) && process.env.RC_ALLOW_LIVE !== '1') {
  console.error('Refusing to run destructive public-share fixtures on port 8080 or 8082. Use the isolated server on 8081.');
  process.exit(2);
}

function record(id, ok, detail = '') {
  results.push({ id, ok, detail });
  console.log(`${ok ? 'PASS' : 'FAIL'}: ${id}${detail ? ` — ${detail}` : ''}`);
}

function encodePath(path) {
  return path.split('/').map(encodeURIComponent).join('/');
}

function davUrl(path) {
  return `/remote.php/dav/files/${encodeURIComponent(USER)}/${encodePath(path)}`;
}

function tokenAuth(token) {
  return `Basic ${Buffer.from(`${token}:`, 'utf8').toString('base64')}`;
}

async function ownerFetch(method, path, options = {}) {
  return fixtureContext.request.fetch(`${BASE_URL}${path}`, {
    ...options,
    method,
    headers: {
      Authorization: AUTH,
      ...(options.headers || {}),
    },
    timeout: 60000,
  });
}

async function putOwnerFile(path, content) {
  const response = await ownerFetch('PUT', davUrl(path), {
    data: content,
    headers: { 'Content-Type': 'text/plain' },
  });
  assert.ok([201, 204].includes(response.status()), `PUT ${path}: ${response.status()}`);
}

async function makeFolder(path) {
  const response = await ownerFetch('MKCOL', davUrl(path));
  assert.equal(response.status(), 201, `MKCOL ${path}: ${response.status()}`);
}

async function ownerText(path) {
  const response = await ownerFetch('GET', davUrl(path));
  assert.equal(response.status(), 200, `GET ${path}: ${response.status()}`);
  return response.text();
}

async function createPublicShare(path, permissions) {
  const form = new URLSearchParams({
    path: `/${path}`,
    shareType: '3',
    permissions: String(permissions),
  });
  const response = await ownerFetch('POST', '/ocs/v2.php/apps/files_sharing/api/v1/shares?format=json', {
    data: form.toString(),
    headers: {
      'Content-Type': 'application/x-www-form-urlencoded',
      'OCS-APIRequest': 'true',
    },
  });
  assert.equal(response.status(), 200, `create share for ${path}: ${response.status()}`);
  const payload = await response.json();
  const share = payload?.ocs?.data;
  assert.ok(share?.token, `No token returned for ${path}`);
  assert.equal(share.permissions, permissions, `Unexpected permissions for ${path}`);
  return share;
}

async function setupFixture() {
  await makeFolder(ROOT);
  const viewFolder = `${ROOT}/view-folder`;
  const editFolder = `${ROOT}/edit-folder`;
  await makeFolder(viewFolder);
  await makeFolder(`${viewFolder}/nested`);
  await makeFolder(editFolder);
  await makeFolder(`${editFolder}/nested`);

  await putOwnerFile(`${viewFolder}/readme.txt`, 'view readme');
  await putOwnerFile(`${viewFolder}/nested/child.txt`, 'view child');
  await putOwnerFile(`${editFolder}/readme.txt`, 'edit readme');
  await putOwnerFile(`${editFolder}/nested/child.txt`, 'edit child');
  await putOwnerFile(`${editFolder}/move-source.txt`, 'move source');
  await putOwnerFile(`${editFolder}/delete-me.txt`, 'delete me');
  await putOwnerFile(`${editFolder}/api-delete-me.txt`, 'api delete me');
  await putOwnerFile(`${ROOT}/view-file.txt`, 'view file');
  await putOwnerFile(`${ROOT}/edit-file.txt`, 'edit file');

  shares.viewFolder = await createPublicShare(viewFolder, 1);
  shares.editFolder = await createPublicShare(editFolder, 31);
  shares.viewFile = await createPublicShare(`${ROOT}/view-file.txt`, 1);
  shares.editFile = await createPublicShare(`${ROOT}/edit-file.txt`, 31);
}

async function cleanupFixture() {
  if (!fixtureContext) return;
  try {
    const response = await ownerFetch('GET', '/ocs/v2.php/apps/files_sharing/api/v1/shares?format=json', {
      headers: { 'OCS-APIRequest': 'true' },
    });
    if (response.ok()) {
      const payload = await response.json();
      for (const share of payload?.ocs?.data || []) {
        if (!String(share.path || '').includes(ROOT)) continue;
        await ownerFetch('DELETE', `/ocs/v2.php/apps/files_sharing/api/v1/shares/${share.id}?format=json`, {
          headers: { 'OCS-APIRequest': 'true' },
        });
      }
    }
  } catch (error) {
    console.error(`Public-share fixture share cleanup: ${error.message}`);
  }

  try {
    const response = await ownerFetch('DELETE', davUrl(ROOT));
    assert.ok([204, 404].includes(response.status()), `DELETE fixture root: ${response.status()}`);
  } catch (error) {
    console.error(`Public-share fixture root cleanup: ${error.message}`);
  }

  // DELETE moves the fixture root to Trash. Remove only entries belonging to
  // this run; never empty another test's Trash.
  try {
    const response = await ownerFetch('PROPFIND', `/remote.php/dav/trashbin/${encodeURIComponent(USER)}/trash/`, {
      headers: { Depth: '1' },
    });
    if (!response.ok() && response.status() !== 207) return;
    const xml = await response.text();
    for (const match of xml.matchAll(/<d:response>([\s\S]*?)<\/d:response>/g)) {
      const block = match[1];
      const original = block.match(/<nc:trashbin-original-location>([\s\S]*?)<\/nc:trashbin-original-location>/);
      const href = block.match(/<d:href>([\s\S]*?)<\/d:href>/);
      if (!original || !href || !original[1].includes(ROOT)) continue;
      const trashUrl = new URL(href[1].replaceAll('&amp;', '&'), BASE_URL).toString();
      await fixtureContext.request.fetch(trashUrl, {
        method: 'DELETE',
        headers: { Authorization: AUTH },
      });
    }
  } catch (error) {
    console.error(`Public-share fixture Trash cleanup: ${error.message}`);
  }
}

async function launchBrowser() {
  const options = { headless: true };
  if (process.env.RC_CHROME_PATH) {
    return chromium.launch({ ...options, executablePath: process.env.RC_CHROME_PATH });
  }
  if (process.env.RC_BROWSER_CHANNEL) {
    return chromium.launch({ ...options, channel: process.env.RC_BROWSER_CHANNEL });
  }
  let lastError;
  for (const channel of ['msedge', 'chrome']) {
    try {
      return await chromium.launch({ ...options, channel });
    } catch (error) {
      lastError = error;
    }
  }
  try {
    return await chromium.launch(options);
  } catch {
    throw lastError;
  }
}

async function openPublic(browser, share, hash = '') {
  const context = await browser.newContext({
    viewport: { width: 1440, height: 900 },
    acceptDownloads: true,
  });
  const page = await context.newPage();
  const pageErrors = [];
  page.on('pageerror', error => pageErrors.push(error.message));
  // Native confirm dialogs are accepted so both immediate and confirmed
  // delete implementations can be exercised by the same test.
  page.on('dialog', dialog => dialog.accept().catch(() => {}));
  const infoResponse = page.waitForResponse(response => {
    const url = new URL(response.url());
    return url.pathname === `/s/${share.token}/api/info`;
  }, { timeout: 30000 });
  try {
    await page.goto(`${BASE_URL}/s/${share.token}${hash}`, {
      waitUntil: 'domcontentloaded',
      timeout: 60000,
    });
    const response = await infoResponse;
    assert.equal(response.status(), 200, `Public info: ${response.status()}`);
    const info = await response.json();
    return { context, page, info, pageErrors };
  } catch (error) {
    await context.close();
    throw error;
  }
}

async function withPublic(browser, share, hash, run) {
  const opened = await openPublic(browser, share, hash);
  try {
    await run(opened);
    assert.deepEqual(opened.pageErrors, [], `Browser page errors: ${opened.pageErrors.join('; ')}`);
  } finally {
    await opened.context.close();
  }
}

function row(page, path) {
  return page.locator(`[data-path="${path}"]`);
}

async function waitForRow(page, path) {
  await row(page, path).first().waitFor({ state: 'visible', timeout: 20000 });
}

async function openContextMenu(page, path) {
  await row(page, path).first().click({ button: 'right' });
  const menu = page.getByTestId('menu-popup');
  await menu.waitFor({ state: 'visible', timeout: 10000 });
  return menu;
}

async function menuLabels(menu) {
  return (await menu.locator('button, a').allInnerTexts()).map(label => label.trim());
}

async function publicJson(page, share, endpoint, options = {}) {
  const response = await page.request.fetch(`${BASE_URL}/s/${share.token}/${endpoint}`, {
    ...options,
    timeout: 60000,
  });
  return response;
}

async function publicList(page, share, path = '') {
  const response = await publicJson(page, share, `api/list${path ? `?path=${encodeURIComponent(path)}` : ''}`);
  assert.equal(response.status(), 200, `Public list: ${response.status()}`);
  return (await response.json()).items || [];
}

async function waitForOwnerMissing(path, timeoutMs = 10000) {
  const deadline = Date.now() + timeoutMs;
  let status = 0;
  while (Date.now() < deadline) {
    const response = await ownerFetch('GET', davUrl(path));
    status = response.status();
    if ([404, 410].includes(status)) return;
    await new Promise(resolve => setTimeout(resolve, 250));
  }
  assert.ok([404, 410].includes(status), `Owner file still exists at ${path} (last status ${status})`);
}

async function selectRow(page, path) {
  await row(page, path).first().click();
  await page.keyboard.press('Space');
  const panel = page.getByTestId('selection-panel');
  await panel.waitFor({ state: 'visible', timeout: 10000 });
  return panel;
}

async function createFolderThroughUi(page, name) {
  await page.getByTestId('new-button').click();
  await page.getByRole('button', { name: 'New folder', exact: true }).click();
  const input = page.locator('input[type="text"]:visible').last();
  await input.waitFor({ state: 'visible', timeout: 10000 });
  await input.fill(name);
  await input.press('Enter');
}

async function uploadThroughUi(page, name, content) {
  await page.getByTestId('new-button').click();
  const input = page.getByTestId('new-menu').locator('input[type="file"]');
  await input.waitFor({ state: 'attached', timeout: 10000 });
  await input.setInputFiles({ name, mimeType: 'text/plain', buffer: Buffer.from(content) });
}

const cases = [
  {
    id: 'PUB-01 single file / view-only / preview, download URL and write rejection',
    async run({ browser }) {
      const share = shares.viewFile;
      await withPublic(browser, share, '', async ({ page, info }) => {
        assert.equal(info.itemType, 'file');
        assert.equal(info.canEdit, false);
        assert.equal(await page.locator('#login-user').count(), 0, 'Public file must not show the login form');
        assert.equal(await page.getByTestId('new-button').count(), 0, 'Single-file view must not show folder creation controls');
        const dialog = page.getByRole('dialog');
        await dialog.waitFor({ state: 'visible', timeout: 20000 });
        const download = dialog.locator('a[download]').first();
        await download.waitFor({ state: 'visible', timeout: 10000 });
        assert.match(await download.getAttribute('href'), new RegExp(`^/s/${share.token}/download`));

        const response = await page.request.fetch(`${BASE_URL}/public.php/webdav/`, {
          method: 'PUT',
          data: 'must not be written',
          headers: { Authorization: tokenAuth(share.token), 'Content-Type': 'text/plain' },
        });
        assert.equal(response.status(), 403, 'View-only public WebDAV must reject PUT');
        assert.equal(await ownerText(`${ROOT}/view-file.txt`), 'view file');
      });
    },
  },
  {
    id: 'PUB-02 single file / editable / preview and public WebDAV update',
    async run({ browser }) {
      const share = shares.editFile;
      await withPublic(browser, share, '', async ({ page, info }) => {
        assert.equal(info.itemType, 'file');
        assert.equal(info.canEdit, true);
        const dialog = page.getByRole('dialog');
        await dialog.waitFor({ state: 'visible', timeout: 20000 });
        assert.equal(await dialog.locator('a[download]').count() > 0, true, 'Editable file link must retain download access');
        assert.equal(await page.getByTestId('new-button').count(), 0, 'A single-file link must not expose folder creation');

        const response = await page.request.fetch(`${BASE_URL}/public.php/webdav/`, {
          method: 'PUT',
          data: 'edited through public link',
          headers: { Authorization: tokenAuth(share.token), 'Content-Type': 'text/plain' },
        });
        assert.ok([200, 204].includes(response.status()), `Editable public WebDAV PUT: ${response.status()}`);
        assert.equal(await ownerText(`${ROOT}/edit-file.txt`), 'edited through public link');
      });
    },
  },
  {
    id: 'PUB-03 folder / view-only / no authenticated or editing actions',
    async run({ browser }) {
      const share = shares.viewFolder;
      // Public API paths are relative to the shared folder, unlike owner DAV paths.
      await withPublic(browser, share, '', async ({ page, info }) => {
        assert.equal(info.itemType, 'folder');
        assert.equal(info.canEdit, false);
        await waitForRow(page, 'readme.txt');
        const problems = [];
        const check = (condition, message) => { if (!condition) problems.push(message); };
        check(await page.locator('#login-user').count() === 0, 'Public folder shows the login form');
        check(await page.getByTestId('new-button').count() === 0, 'Read-only link must hide New');
        check(await page.getByTestId('buffer-button').count() === 0, 'Read-only link must hide Buffer');
        check(await page.getByTestId('share-current-folder').count() === 0, 'Public link must not offer re-sharing');
        check(await page.getByTestId('breadcrumb-favorite').count() === 0, 'Public link must not offer favorites');

        const menu = await openContextMenu(page, 'readme.txt');
        const labels = await menuLabels(menu);
        for (const forbidden of ['Rename', 'Add to buffer', 'Delete', 'Share', 'Details', 'Add to favorites']) {
          check(!labels.includes(forbidden), `Read-only context menu contains ${forbidden}`);
        }
        await page.keyboard.press('Escape');
        const panel = await selectRow(page, 'readme.txt');
        const panelText = await panel.innerText();
        for (const forbidden of ['Add to buffer', 'Delete', 'Share']) {
          check(!panelText.includes(forbidden), `Read-only selection panel contains ${forbidden}`);
        }
        assert.equal(problems.length, 0, problems.join('; '));
      });
    },
  },
  {
    id: 'PUB-04 folder / view-only / public API rejects every write',
    async run({ browser }) {
      const share = shares.viewFolder;
      await withPublic(browser, share, '', async ({ page }) => {
        await waitForRow(page, 'readme.txt');
        const calls = [
          ['api/mkdir', { path: '', name: `forbidden-${RUN_ID}` }],
          ['api/rename', { path: 'readme.txt', newName: `forbidden-${RUN_ID}.txt` }],
          ['api/delete', { paths: ['readme.txt'] }],
          ['api/move', { sources: ['readme.txt'], destDir: 'nested' }],
        ];
        for (const [endpoint, body] of calls) {
          const response = await publicJson(page, share, endpoint, {
            method: 'POST',
            data: JSON.stringify(body),
            headers: { 'Content-Type': 'application/json' },
          });
          assert.equal(response.status(), 403, `${endpoint} must reject a read-only link`);
        }
        const upload = await publicJson(page, share, 'api/upload?path=forbidden.txt', {
          method: 'POST',
          data: 'forbidden',
        });
        assert.equal(upload.status(), 403, 'Upload must reject a read-only link');
        const names = (await publicList(page, share)).map(item => item.name).sort();
        assert.deepEqual(names, ['nested', 'readme.txt'], 'Rejected writes must not change the shared folder');
      });
    },
  },
  {
    id: 'PUB-05 folder / view-only / deep link, nested navigation and preview',
    async run({ browser }) {
      const share = shares.viewFolder;
      await withPublic(browser, share, '#/files/nested', async ({ page }) => {
        await waitForRow(page, 'nested/child.txt');
        assert.equal(await row(page, 'readme.txt').count(), 0, 'Deep link must open the nested folder, not the root');
        await row(page, 'nested/child.txt').first().dblclick();
        const dialog = page.getByRole('dialog');
        await dialog.waitFor({ state: 'visible', timeout: 15000 });
        assert.ok((await dialog.innerText()).includes('child.txt'), 'Preview must open the clicked file');
        await dialog.getByRole('button', { name: 'Back', exact: true }).click();
        await waitForRow(page, 'nested/child.txt');
        await page.evaluate(() => { window.location.hash = '#/files'; });
        await waitForRow(page, 'readme.txt');
      });
    },
  },
  {
    id: 'PUB-06 folder / editable / create folder and upload through UI',
    async run({ browser }) {
      const share = shares.editFolder;
      const ownerFolder = `${ROOT}/edit-folder`;
      const created = `created-${RUN_ID}`;
      const uploaded = `uploaded-${RUN_ID}.txt`;
      await withPublic(browser, share, '', async ({ page, info }) => {
        assert.equal(info.canEdit, true);
        await waitForRow(page, 'readme.txt');
        await page.getByTestId('new-button').waitFor({ state: 'visible', timeout: 10000 });
        await createFolderThroughUi(page, created);
        await waitForRow(page, created);
        await uploadThroughUi(page, uploaded, 'uploaded through public link');
        await waitForRow(page, uploaded);
        assert.equal(await ownerText(`${ownerFolder}/${uploaded}`), 'uploaded through public link');
      });
    },
  },
  {
    id: 'PUB-07 folder / editable / rename and move through UI',
    async run({ browser }) {
      const share = shares.editFolder;
      const ownerFolder = `${ROOT}/edit-folder`;
      const oldName = 'readme.txt';
      const newName = `renamed-${RUN_ID}.txt`;
      const newPath = newName;
      await withPublic(browser, share, '', async ({ page }) => {
        await waitForRow(page, oldName);
        let menu = await openContextMenu(page, oldName);
        await menu.getByRole('button', { name: 'Rename', exact: true }).click();
        const input = row(page, oldName).locator('input[type="text"]');
        await input.waitFor({ state: 'visible', timeout: 10000 });
        await input.fill(newName);
        await input.press('Enter');
        await waitForRow(page, newPath);
        await waitForOwnerMissing(`${ownerFolder}/${oldName}`);
        assert.equal(await ownerText(`${ownerFolder}/${newName}`), 'edit readme');

        const source = 'move-source.txt';
        menu = await openContextMenu(page, source);
        await menu.getByRole('button', { name: 'Add to buffer', exact: true }).click();
        await row(page, 'nested').first().dblclick();
        await waitForRow(page, 'nested/child.txt');
        await page.getByTestId('buffer-button').click();
        await page.getByRole('button', { name: 'Move here', exact: true }).click();
        await waitForRow(page, 'nested/move-source.txt');
        await waitForOwnerMissing(`${ownerFolder}/${source}`);
        assert.equal(await ownerText(`${ownerFolder}/nested/move-source.txt`), 'move source');
      });
    },
  },
  {
    id: 'PUB-08 folder / editable / delete through UI changes server state',
    async run({ browser }) {
      const share = shares.editFolder;
      const ownerFolder = `${ROOT}/edit-folder`;
      const path = 'delete-me.txt';
      await withPublic(browser, share, '', async ({ page }) => {
        await waitForRow(page, path);
        const menu = await openContextMenu(page, path);
        await menu.getByRole('button', { name: 'Delete', exact: true }).click();
        // Also support a custom confirmation dialog if one is introduced.
        const confirmation = page.getByRole('dialog').getByRole('button', { name: /^(Delete|Confirm)$/i });
        if (await confirmation.count()) await confirmation.first().click();
        await waitForOwnerMissing(`${ownerFolder}/${path}`);
        const names = (await publicList(page, share)).map(item => item.name);
        assert.ok(!names.includes('delete-me.txt'), 'Deleted item must disappear from the public folder listing');
      });
    },
  },
  {
    id: 'PUB-09 folder / editable / public delete API changes server state',
    async run({ browser }) {
      const share = shares.editFolder;
      const ownerFolder = `${ROOT}/edit-folder`;
      const path = 'api-delete-me.txt';
      await withPublic(browser, share, '', async ({ page }) => {
        await waitForRow(page, path);
        const response = await publicJson(page, share, 'api/delete', {
          method: 'POST',
          data: JSON.stringify({ paths: [path] }),
          headers: { 'Content-Type': 'application/json' },
        });
        assert.equal(response.status(), 200, `Editable public delete API: ${response.status()}`);
        await waitForOwnerMissing(`${ownerFolder}/${path}`);
        const names = (await publicList(page, share)).map(item => item.name);
        assert.ok(!names.includes(path), 'API-deleted item must disappear from the public folder listing');
      });
    },
  },
];

async function runCase(browser, test) {
  try {
    await test.run({ browser });
    record(test.id, true);
  } catch (error) {
    record(test.id, false, error.message.split('\n')[0]);
  }
}

async function main() {
  const browser = await launchBrowser();
  fixtureContext = await browser.newContext();
  try {
    await setupFixture();
    const only = process.env.RC_ONLY || '';
    for (const test of cases) {
      if (!only || test.id.includes(only)) await runCase(browser, test);
    }
  } finally {
    await cleanupFixture();
    await fixtureContext.close();
    await browser.close();
  }
  const passed = results.filter(result => result.ok).length;
  console.log(`\nSummary: ${passed}/${results.length} tests passed.`);
  if (passed !== results.length) process.exitCode = 1;
}

main().catch(error => {
  console.error(error);
  process.exitCode = 2;
});
