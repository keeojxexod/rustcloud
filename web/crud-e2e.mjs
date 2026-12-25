// Browser E2E tests for CRUD-01 and CRUD-03 through CRUD-08.
// Run from web/ with:
//   RC_PASS='<password>' RC_CHROME_PATH='C:/Program Files/Google/Chrome/Application/chrome.exe' node crud-e2e.mjs
// RC_BASE_URL and RC_USER can be overridden. No application source files are changed.

import { chromium } from 'playwright';
import assert from 'node:assert/strict';
import { pathToFileURL } from 'node:url';

const BASE_URL = process.env.RC_BASE_URL || 'http://127.0.0.1:8080';
const USER = process.env.RC_USER || 'demo';
const PASS = process.env.RC_PASS || '';
const RUN_ID = `${Date.now()}_${Math.random().toString(36).slice(2, 8)}`;
const AUTH = `Basic ${Buffer.from(`${USER}:${PASS}`, 'utf8').toString('base64')}`;
const results = [];

if (!PASS) {
  console.error('Set RC_PASS to the test user password before running this suite.');
  process.exit(2);
}

function record(id, ok, detail = '') {
  results.push({ id, ok, detail });
  console.log(`${ok ? 'PASS' : 'FAIL'}: ${id}${detail ? ` — ${detail}` : ''}`);
}

function encodePath(path) {
  return path.split('/').map((part) => encodeURIComponent(part)).join('/');
}

function davUrl(path) {
  return `${BASE_URL}/remote.php/dav/files/${encodeURIComponent(USER)}/${encodePath(path)}`;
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

async function login(page, { silentWs = true, failWs = false } = {}) {
  if (failWs) {
    await page.addInitScript(() => {
      window.__wsShouldFail = true;
      class ControlledWebSocket {
        constructor() {
          setTimeout(() => {
            if (window.__wsShouldFail) {
              this.onerror?.();
              this.onclose?.();
            } else {
              this.onopen?.();
            }
          }, 0);
        }
        send() {
          if (!window.__wsShouldFail) {
            setTimeout(() => this.onmessage?.({ data: 'authenticated' }), 0);
          }
        }
        close() {}
      }
      window.WebSocket = ControlledWebSocket;
    });
  } else if (silentWs) {
    // CRUD and most feature tests do not depend on live WebSocket reloads.
    // A silent socket keeps background notifications from detaching menus.
    await page.addInitScript(() => {
      class SilentWebSocket {
        constructor() {
          setTimeout(() => this.onopen?.(), 0);
        }
        send() {}
        close() {}
      }
      window.WebSocket = SilentWebSocket;
    });
  }
  await page.goto(BASE_URL, { waitUntil: 'networkidle' });
  await page.locator('#login-user').fill(USER);
  await page.locator('#login-pass').fill(PASS);
  await page.getByRole('button', { name: 'Sign in' }).click();
  await page.locator('[data-testid="new-button"]').waitFor({ timeout: 15000 });
}

async function request(page, method, path, options = {}) {
  return page.request.fetch(davUrl(path), {
    ...options,
    method,
    headers: {
      Authorization: AUTH,
      ...(options.headers || {}),
    },
  });
}

async function propfind(page, path) {
  return request(page, 'PROPFIND', path, { headers: { Depth: '0' } });
}

async function putFile(page, path, content = 'test content') {
  const response = await request(page, 'PUT', path, {
    headers: { 'Content-Type': 'text/plain' },
    data: content,
  });
  assert.ok(response.status() === 201 || response.status() === 204, `PUT ${path} failed: ${response.status()}`);
}

async function refresh(page) {
  await page.reload({ waitUntil: 'domcontentloaded', timeout: 60000 });
  await page.locator('[data-testid="new-button"]').waitFor({ timeout: 60000 });
}

function row(page, path) {
  return page.locator(`[data-path="${path}"]`);
}

async function openNewFolderEditor(page) {
  await page.locator('[data-testid="new-button"]').click();
  await page.getByRole('button', { name: 'New folder', exact: true }).first().click();
  const input = page.locator('input:focus');
  await input.waitFor({ state: 'visible', timeout: 5000 });
  return input;
}

async function makeTestRoot(page, id) {
  const root = `webqa_crud_${RUN_ID}_${id}`;
  const response = await request(page, 'MKCOL', root);
  assert.equal(response.status(), 201, `Could not create test root ${root}: ${response.status()}`);
  await refresh(page);
  await page.evaluate((name) => { window.location.hash = `#/files/${name}`; }, root);
  await page.waitForFunction((name) => window.location.hash.split('?')[0] === `#/files/${name}`, root, { timeout: 10000 });
  await page.locator('[data-testid="new-button"]').waitFor({ timeout: 10000 });
  return root;
}

function decodeXml(value) {
  return value
    .replaceAll('&lt;', '<')
    .replaceAll('&gt;', '>')
    .replaceAll('&quot;', '"')
    .replaceAll('&apos;', "'")
    .replaceAll('&amp;', '&');
}

async function cleanupTestRoot(page, root, options = {}) {
  try {
    const sharesResponse = await page.request.get(
      `${BASE_URL}/ocs/v2.php/apps/files_sharing/api/v1/shares?format=json`,
      { headers: { Authorization: AUTH, 'OCS-APIRequest': 'true' }, timeout: 60000 },
    );
    if (sharesResponse.ok()) {
      const payload = await sharesResponse.json();
      for (const share of payload?.ocs?.data || []) {
        const sharePath = `${share.path || ''} ${share.item_source || ''}`;
        if (!sharePath.includes(root)) continue;
        await page.request.delete(
          `${BASE_URL}/ocs/v2.php/apps/files_sharing/api/v1/shares/${share.id}?format=json`,
          { headers: { Authorization: AUTH, 'OCS-APIRequest': 'true' }, timeout: 60000 },
        );
      }
    }
  } catch (error) {
    console.error(`Cleanup shares failed for ${root}: ${error.message}`);
  }

  try {
    await request(page, 'DELETE', root, { timeout: 60000 });
  } catch (error) {
    console.error(`Cleanup DELETE failed for ${root}: ${error.message}`);
  }

  if (options.emptyTrash) {
    try {
      const response = await page.request.fetch(
        `${BASE_URL}/remote.php/dav/trashbin/${encodeURIComponent(USER)}/trash/`,
        { method: 'DELETE', headers: { Authorization: AUTH }, timeout: 60000 },
      );
      if (!response.ok() && response.status() !== 204) {
        console.error(`Cleanup Trash failed for ${root}: HTTP ${response.status()}`);
      }
    } catch (error) {
      console.error(`Cleanup Trash failed for ${root}: ${error.message}`);
    }
    return;
  }

  if (options.skipTrashCleanup) return;

  try {
    const response = await page.request.fetch(
      `${BASE_URL}/remote.php/dav/trashbin/${encodeURIComponent(USER)}/trash/`,
      {
        method: 'PROPFIND',
        headers: { Authorization: AUTH, Depth: '1' },
        timeout: 60000,
      },
    );
    if (!response.ok() && response.status() !== 207) return;
    const xml = await response.text();
    for (const match of xml.matchAll(/<d:response>([\s\S]*?)<\/d:response>/g)) {
      const block = match[1];
      const original = block.match(/<nc:trashbin-original-location>([\s\S]*?)<\/nc:trashbin-original-location>/);
      const href = block.match(/<d:href>([\s\S]*?)<\/d:href>/);
      if (!original || !href) continue;
      const originalPath = decodeXml(original[1]).replaceAll('\\', '/');
      if (!originalPath.includes(root)) continue;
      const trashUrl = new URL(decodeXml(href[1]), BASE_URL).toString();
      await page.request.delete(trashUrl, { headers: { Authorization: AUTH }, timeout: 60000 });
    }
  } catch (error) {
    console.error(`Cleanup Trash failed for ${root}: ${error.message}`);
  }
}

// List Trash once per run instead of after every test. Each listing can be
// expensive when earlier tests have left deleted folders behind.
async function cleanupTrashForRun(page, runId, { all = false } = {}) {
  const response = await page.request.fetch(
    `${BASE_URL}/remote.php/dav/trashbin/${encodeURIComponent(USER)}/trash/`,
    {
      method: 'PROPFIND',
      headers: { Authorization: AUTH, Depth: '1' },
      timeout: 120000,
    },
  );
  if (!response.ok() && response.status() !== 207) {
    throw new Error(`Trash listing failed: ${response.status()}`);
  }
  const xml = await response.text();
  const marker = all ? 'webqa_crud_' : `webqa_crud_${runId}_`;
  for (const match of xml.matchAll(/<d:response>([\s\S]*?)<\/d:response>/g)) {
    const block = match[1];
    const original = block.match(/<nc:trashbin-original-location>([\s\S]*?)<\/nc:trashbin-original-location>/);
    const href = block.match(/<d:href>([\s\S]*?)<\/d:href>/);
    if (!original || !href) continue;
    const originalPath = decodeXml(original[1]).replaceAll('\\', '/');
    if (!originalPath.includes(marker)) continue;
    const trashUrl = new URL(decodeXml(href[1]), BASE_URL).toString();
    const deleted = await page.request.delete(trashUrl, { headers: { Authorization: AUTH }, timeout: 120000 });
    if (!deleted.ok() && deleted.status() !== 204) {
      console.error(`Cleanup Trash entry failed: ${deleted.status()} ${trashUrl}`);
    }
  }
}

function requestsOf(requests, method, since = 0) {
  return requests.slice(since).filter((entry) => entry.method === method);
}

function responsesOf(responses, method, since = 0) {
  return responses.slice(since).filter((entry) => entry.method === method);
}

async function waitForServerStatus(page, path, expectedStatus, timeoutMs = 10000) {
  const deadline = Date.now() + timeoutMs;
  let status = 0;
  while (Date.now() < deadline) {
    status = (await propfind(page, path)).status();
    if (status === expectedStatus) return;
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  assert.equal(status, expectedStatus, `Server path ${path} did not reach status ${expectedStatus}`);
}

async function assertSingleMove(page, requests, since, destinationPath) {
  const deadline = Date.now() + 10000;
  let moves = [];
  while (Date.now() < deadline) {
    moves = requestsOf(requests, 'MOVE', since);
    if (moves.length > 0) break;
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  assert.equal(moves.length, 1, `Expected one MOVE, got ${moves.length}`);
  assert.equal(moves[0].headers.overwrite, 'F');
  const destination = decodeURIComponent(moves[0].headers.destination || '');
  assert.ok(destination.endsWith(destinationPath), `Unexpected Destination: ${destination}`);
  await waitForServerStatus(page, destinationPath, 207);
}

const cases = [
  {
    id: 'CRUD-01',
    async run({ page, root, requests }) {
      const name = `create_${RUN_ID}`;
      const path = `${root}/${name}`;
      const input = await openNewFolderEditor(page);
      await input.fill(name);
      const since = requests.length;
      await input.press('Enter');
      await row(page, path).waitFor({ state: 'visible', timeout: 10000 });
      assert.equal(requestsOf(requests, 'MKCOL', since).length, 1);
      assert.equal((await propfind(page, path)).status(), 207);
    },
  },
  {
    id: 'CRUD-03',
    async run({ page, root, requests }) {
      // The documented contract allows either validation or the New folder fallback.
      // Both variants must never send an empty path or create an unintended duplicate.
      for (const key of ['Enter', 'Tab']) {
        await refresh(page);
        requests.length = 0;
        const input = await openNewFolderEditor(page);
        await input.fill('');
        await input.press(key);
        await page.waitForTimeout(600);
        const creates = requestsOf(requests, 'MKCOL');
        const fallbackPath = `${root}/New folder`;
        if (creates.length === 0) {
          assert.equal((await propfind(page, fallbackPath)).status(), 404);
        } else {
          assert.equal(creates.length, 1, `Expected at most one MKCOL for ${key}`);
          await row(page, fallbackPath).waitFor({ state: 'visible', timeout: 10000 });
          assert.equal((await propfind(page, fallbackPath)).status(), 207);
          // Remove the fallback before the next variant so both start cleanly.
          const removed = await request(page, 'DELETE', fallbackPath);
          assert.ok(removed.status() === 204 || removed.status() === 404);
          await refresh(page);
        }
      }
    },
  },
  {
    id: 'CRUD-04',
    async run({ page, root, requests, responses }) {
      const name = `duplicate_${RUN_ID}`;
      const path = `${root}/${name}`;
      assert.equal((await request(page, 'MKCOL', path)).status(), 201);
      await refresh(page);
      const input = await openNewFolderEditor(page);
      await input.fill(name);
      const requestSince = requests.length;
      const responseSince = responses.length;
      await input.press('Enter');
      await page.waitForTimeout(700);
      const failedResponses = responsesOf(responses, 'MKCOL', responseSince).filter((entry) => entry.status >= 400);
      assert.ok(failedResponses.length > 0, 'Duplicate MKCOL must return an error response');
      assert.equal(requestsOf(requests, 'MKCOL', requestSince).length, 1);
      assert.equal(await row(page, path).count(), 1);
      assert.equal((await propfind(page, path)).status(), 207);
      // The same name is valid in a different parent folder.
      assert.equal((await request(page, 'MKCOL', `${root}/other`)).status(), 201);
      assert.equal((await request(page, 'MKCOL', `${root}/other/${name}`)).status(), 201);
    },
  },
  {
    id: 'CRUD-05',
    async run({ page, root, requests }) {
      const oldFile = `${root}/rename_${RUN_ID}.txt`;
      const newFile = `${root}/renamed_${RUN_ID}.txt`;
      await putFile(page, oldFile, 'file-content');
      const oldFolder = `${root}/folder_${RUN_ID}`;
      const newFolder = `${root}/renamed_folder_${RUN_ID}`;
      assert.equal((await request(page, 'MKCOL', oldFolder)).status(), 201);
      await putFile(page, `${oldFolder}/child.txt`, 'child-content');
      await refresh(page);

      await row(page, oldFile).click();
      await page.keyboard.press('F2');
      const fileInput = row(page, oldFile).locator('input[type="text"]');
      await fileInput.waitFor({ state: 'visible' });
      await fileInput.fill(`renamed_${RUN_ID}.txt`);
      const fileSince = requests.length;
      await fileInput.press('Enter');
      await row(page, newFile).waitFor({ state: 'visible', timeout: 10000 });
      await assertSingleMove(page, requests, fileSince, newFile);
      assert.equal((await propfind(page, oldFile)).status(), 404);
      assert.equal((await propfind(page, newFile)).status(), 207);
      assert.equal(await (await request(page, 'GET', newFile)).text(), 'file-content');

      await refresh(page);
      await row(page, oldFolder).click();
      await page.keyboard.press('F2');
      const folderInput = row(page, oldFolder).locator('input[type="text"]');
      await folderInput.waitFor({ state: 'visible' });
      await folderInput.fill(`renamed_folder_${RUN_ID}`);
      const folderSince = requests.length;
      await folderInput.press('Enter');
      await row(page, newFolder).waitFor({ state: 'visible', timeout: 10000 });
      await assertSingleMove(page, requests, folderSince, newFolder);
      assert.equal((await propfind(page, `${newFolder}/child.txt`)).status(), 207);
      assert.equal(await (await request(page, 'GET', `${newFolder}/child.txt`)).text(), 'child-content');
    },
  },
  {
    id: 'CRUD-06',
    async run({ page, root, requests }) {
      const oldFile = `${root}/escape_${RUN_ID}.txt`;
      const newFile = `${root}/should_not_exist_${RUN_ID}.txt`;
      await putFile(page, oldFile, 'unchanged-content');
      await refresh(page);
      await row(page, oldFile).click();
      await page.keyboard.press('F2');
      const input = row(page, oldFile).locator('input[type="text"]');
      await input.waitFor({ state: 'visible' });
      await input.fill(`should_not_exist_${RUN_ID}.txt`);
      const since = requests.length;
      await input.press('Escape');
      await page.waitForTimeout(600);
      assert.equal(requestsOf(requests, 'MOVE', since).length, 0);
      assert.equal((await propfind(page, oldFile)).status(), 207);
      assert.equal((await propfind(page, newFile)).status(), 404);
      assert.equal(await (await request(page, 'GET', oldFile)).text(), 'unchanged-content');
    },
  },
  {
    id: 'CRUD-07',
    async run({ page, root, requests }) {
      const oldFile = `${root}/blur_${RUN_ID}.txt`;
      const newFile = `${root}/blur_renamed_${RUN_ID}.txt`;
      await putFile(page, oldFile, 'blur-content');
      await refresh(page);
      await row(page, oldFile).click();
      await page.keyboard.press('F2');
      const input = row(page, oldFile).locator('input[type="text"]');
      await input.waitFor({ state: 'visible' });
      await input.fill(`blur_renamed_${RUN_ID}.txt`);
      const since = requests.length;
      await input.press('Tab');
      await row(page, newFile).waitFor({ state: 'visible', timeout: 10000 });
      await assertSingleMove(page, requests, since, newFile);
      assert.equal((await propfind(page, newFile)).status(), 207);
      // A second blur with an unchanged value must not issue another MOVE.
      const afterFirst = requests.length;
      await page.keyboard.press('Tab');
      await page.waitForTimeout(400);
      assert.equal(requestsOf(requests, 'MOVE', afterFirst).length, 0);
    },
  },
  {
    id: 'CRUD-08',
    async run({ page, root, requests }) {
      const oldFile = `${root}/note_${RUN_ID}.txt`;
      const newFile = `${root}/note_renamed_${RUN_ID}.txt`;
      const oldArchive = `${root}/archive_${RUN_ID}.tar.gz`;
      const newArchive = `${root}/archive_renamed_${RUN_ID}.tar.gz`;
      await putFile(page, oldFile, 'note-content');
      await putFile(page, oldArchive, 'archive-content');
      await refresh(page);

      await row(page, oldFile).dblclick();
      const inspector = page.locator('aside').last();
      const renameButton = inspector.locator('button[data-tooltip$="Click to rename"]');
      await renameButton.waitFor({ state: 'visible', timeout: 5000 });
      await renameButton.click();
      const input = inspector.locator('input[type="text"]');
      await input.waitFor({ state: 'visible' });
      await input.fill(`note_renamed_${RUN_ID}`);
      const fileSince = requests.length;
      await input.press('Enter');
      // Opening a file also opens the inline Lightbox, which hides the list.
      // Wait for the server MOVE first, then close the preview before checking
      // that the renamed row is visible again.
      await assertSingleMove(page, requests, fileSince, newFile);
      await page.keyboard.press('Escape');
      await row(page, newFile).waitFor({ state: 'visible', timeout: 10000 });
      assert.equal(await (await request(page, 'GET', newFile)).text(), 'note-content');

      await page.evaluate((name) => { window.location.hash = `#/files/${name}`; }, root);
      await refresh(page);
      await row(page, oldArchive).dblclick();
      const archiveInspector = page.locator('aside').last();
      const archiveButton = archiveInspector.locator('button[data-tooltip$="Click to rename"]');
      await archiveButton.waitFor({ state: 'visible', timeout: 5000 });
      await archiveButton.click();
      const archiveInput = archiveInspector.locator('input[type="text"]');
      await archiveInput.waitFor({ state: 'visible' });
      // Inspector preserves only the final extension: .tar.gz -> .gz.
      await archiveInput.fill(`archive_renamed_${RUN_ID}.tar`);
      const archiveSince = requests.length;
      await archiveInput.press('Enter');
      await assertSingleMove(page, requests, archiveSince, newArchive);
      await page.keyboard.press('Escape');
      await row(page, newArchive).waitFor({ state: 'visible', timeout: 10000 });
      assert.equal(await (await request(page, 'GET', newArchive)).text(), 'archive-content');
    },
  },
];

async function runCase(browser, testCase, options = {}) {
  if (testCase.skip) {
    console.log(`SKIP: ${testCase.id} — ${testCase.skip}`);
    return;
  }
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
  const page = await context.newPage();
  const requests = [];
  const responses = [];
  const state = { root: `webqa_crud_${RUN_ID}_${testCase.id}`, created: false };
  page.on('request', (request) => {
    if (['MKCOL', 'MOVE', 'PUT', 'DELETE'].includes(request.method())) {
      requests.push({ method: request.method(), url: request.url(), headers: request.headers() });
    }
  });
  page.on('response', (response) => {
    if (['MKCOL', 'MOVE', 'PUT', 'DELETE'].includes(response.request().method())) {
      responses.push({ method: response.request().method(), url: response.url(), status: response.status() });
    }
  });

  try {
    if (testCase.blockWs) await page.route('**/ws', (route) => route.abort('failed'));
    if (testCase.beforeLogin) await testCase.beforeLogin(page);
    await login(page, { silentWs: !testCase.realWs, failWs: testCase.failWs });
    state.created = true;
    state.root = await makeTestRoot(page, testCase.id);
    await testCase.run({ page, root: state.root, requests, responses });
    record(testCase.id, true);
  } catch (error) {
    record(testCase.id, false, error.message);
  } finally {
    if (state.created) await cleanupTestRoot(page, state.root, options);
    await context.close();
  }
}

async function main() {
  const browser = await launchBrowser();
  try {
    for (const testCase of cases) await runCase(browser, testCase);
  } finally {
    await browser.close();
  }
  const passed = results.filter((result) => result.ok).length;
  console.log(`\nSummary: ${passed}/${results.length} tests passed.`);
  if (passed !== results.length) process.exitCode = 1;
}

export {
  BASE_URL,
  USER,
  PASS,
  AUTH,
  RUN_ID,
  results,
  encodePath,
  davUrl,
  launchBrowser,
  login,
  request,
  propfind,
  putFile,
  refresh,
  row,
  openNewFolderEditor,
  makeTestRoot,
  cleanupTestRoot,
  cleanupTrashForRun,
  requestsOf,
  responsesOf,
  waitForServerStatus,
  assertSingleMove,
  runCase,
};

const isMain = process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href;
if (isMain) {
  main().catch((error) => {
    console.error(error);
    process.exitCode = 2;
  });
}
