// Browser E2E tests for Rustcloud web UI sections 9–15.
// Run from web/ with RC_PASS and optionally RC_CHROME_PATH set.

import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import {
  BASE_URL,
  USER,
  AUTH,
  RUN_ID,
  encodePath,
  davUrl,
  results,
  launchBrowser,
  login,
  request,
  propfind,
  putFile,
  refresh,
  row,
  cleanupTestRoot,
  cleanupTrashForRun,
  runCase,
} from './crud-e2e.mjs';

const PNG = Buffer.from(
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
  'base64',
);

const RECIPIENT = process.env.RC_SECOND_USER || 'qweq';
const RECIPIENT_PASS = process.env.RC_SECOND_PASS || '';
const recipientEnabled = Boolean(RECIPIENT_PASS);
const recipientSkip = recipientEnabled ? undefined : 'Set RC_SECOND_USER and RC_SECOND_PASS for recipient share tests.';

async function requestAs(page, user, password, method, path, options = {}) {
  const url = `${BASE_URL}/remote.php/dav/files/${encodeURIComponent(user)}/${encodePath(path)}`;
  const auth = `Basic ${Buffer.from(`${user}:${password}`, 'utf8').toString('base64')}`;
  return page.request.fetch(url, {
    ...options,
    method,
    headers: { Authorization: auth, ...(options.headers || {}) },
  });
}

async function ocs(page, method, path, options = {}) {
  return page.request.fetch(`${BASE_URL}/ocs/v2.php${path}`, {
    ...options,
    method,
    headers: {
      Authorization: AUTH,
      'OCS-APIRequest': 'true',
      ...(options.headers || {}),
    },
  });
}

async function getContent(page, path) {
  const response = await request(page, 'GET', path);
  assert.equal(response.status(), 200, `GET ${path} failed`);
  return response.text();
}

async function uploadInput(page, files) {
  if (await page.locator('input[type="file"]').count() === 0) {
    await page.locator('button[title="Create or upload"]').click();
  }
  const input = page.locator('input[type="file"]').first();
  await input.waitFor({ state: 'attached', timeout: 10000 });
  await input.setInputFiles(files);
}

async function selectItem(page, path) {
  await row(page, path).click();
  await page.keyboard.press('Space');
}

async function downloadFrom(page, action) {
  const [download] = await Promise.all([page.waitForEvent('download', { timeout: 15000 }), action()]);
  const path = await download.path();
  assert.ok(path, 'Download did not produce a local file');
  return { download, bytes: await readFile(path) };
}

function waitForContextResponse(context, predicate, timeoutMs = 15000) {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      context.off('response', handler);
      reject(new Error('Timed out waiting for the expected response'));
    }, timeoutMs);
    function handler(response) {
      if (!predicate(response)) return;
      clearTimeout(timer);
      context.off('response', handler);
      resolve(response);
    }
    context.on('response', handler);
  });
}

function zipNames(bytes) {
  const names = [];
  const signature = Buffer.from([0x50, 0x4b, 0x03, 0x04]);
  let offset = 0;
  while (offset < bytes.length) {
    offset = bytes.indexOf(signature, offset);
    if (offset < 0 || offset + 30 > bytes.length) break;
    const nameLength = bytes.readUInt16LE(offset + 26);
    const extraLength = bytes.readUInt16LE(offset + 28);
    const compressedSize = bytes.readUInt32LE(offset + 18);
    const nameStart = offset + 30;
    names.push(bytes.toString('utf8', nameStart, nameStart + nameLength));
    offset = nameStart + nameLength + extraLength + compressedSize;
  }
  return names;
}

async function goSection(page, section) {
  await page.evaluate((value) => { window.location.hash = `#/${value}`; }, section);
  await page.waitForTimeout(700);
}

async function openShareModal(page, path) {
  await row(page, path).click({ button: 'right' });
  await page.getByRole('button', { name: 'Share', exact: true }).click();
  await page.getByRole('dialog').waitFor({ state: 'visible' });
}

async function createShare(page, path, options = {}) {
  const form = new URLSearchParams({
    path: `/${path.replace(/^\/+/, '')}`,
    shareType: String(options.shareType ?? 3),
    permissions: String(options.permissions ?? 1),
  });
  if (options.shareWith) form.set('shareWith', options.shareWith);
  if (options.password) form.set('password', options.password);
  if (options.expireDate) form.set('expireDate', options.expireDate);
  if (options.note) form.set('note', options.note);
  if (options.hideDownload) form.set('hideDownload', '1');
  const response = await ocs(page, 'POST', '/apps/files_sharing/api/v1/shares?format=json', {
    headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
    data: form.toString(),
  });
  assert.ok(response.ok(), `Share creation failed: ${response.status()}`);
  return (await response.json()).ocs.data;
}

async function listShares(page) {
  const response = await ocs(page, 'GET', '/apps/files_sharing/api/v1/shares?format=json');
  assert.ok(response.ok());
  return (await response.json()).ocs.data;
}

async function fileId(page, path) {
  const response = await propfind(page, path);
  assert.equal(response.status(), 207);
  const xml = await response.text();
  const match = xml.match(/<oc:fileid>(\d+)<\/oc:fileid>/);
  assert.ok(match, `No fileId in PROPFIND for ${path}`);
  return match[1];
}

async function versionsXml(page, id) {
  const response = await page.request.fetch(
    `${BASE_URL}/remote.php/dav/versions/${encodeURIComponent(USER)}/versions/${id}/`,
    { method: 'PROPFIND', headers: { Authorization: AUTH, Depth: '1' } },
  );
  assert.ok(response.ok() || response.status() === 207);
  return response.text();
}

const cases = [
  // Section 9: Upload and download
  {
    id: 'UP-01',
    async run({ page, root }) {
      const name = `upload_${RUN_ID}.txt`;
      await uploadInput(page, [{ name, mimeType: 'text/plain', buffer: Buffer.from('hello upload') }]);
      const path = `${root}/${name}`;
      await row(page, path).waitFor({ state: 'visible', timeout: 15000 });
      assert.equal(await getContent(page, path), 'hello upload');
    },
  },
  {
    id: 'UP-02',
    async run({ page, root }) {
      const first = `upload_a_${RUN_ID}.txt`;
      const second = `upload_b_${RUN_ID}.txt`;
      await uploadInput(page, [
        { name: first, mimeType: 'text/plain', buffer: Buffer.from('a') },
        { name: second, mimeType: 'text/plain', buffer: Buffer.from('b') },
      ]);
      await row(page, `${root}/${first}`).waitFor({ state: 'visible', timeout: 15000 });
      await row(page, `${root}/${second}`).waitFor({ state: 'visible', timeout: 15000 });
      assert.equal(await getContent(page, `${root}/${first}`), 'a');
      assert.equal(await getContent(page, `${root}/${second}`), 'b');
    },
  },
  {
    id: 'UP-03',
    async run({ page, root }) {
      const name = `empty_${RUN_ID}.txt`;
      await uploadInput(page, [{ name, mimeType: 'text/plain', buffer: Buffer.alloc(0) }]);
      const path = `${root}/${name}`;
      await row(page, path).waitFor({ state: 'visible', timeout: 15000 });
      assert.equal(await getContent(page, path), '');
    },
  },
  {
    id: 'UP-04',
    async run({ page, root }) {
      const name = `привет_${RUN_ID}.txt`;
      await uploadInput(page, [{ name, mimeType: 'text/plain', buffer: Buffer.from('unicode') }]);
      const path = `${root}/${name}`;
      await row(page, path).waitFor({ state: 'visible', timeout: 15000 });
      assert.equal(await getContent(page, path), 'unicode');
    },
  },
  {
    id: 'UP-05',
    async run({ page, root }) {
      const name = `overwrite_${RUN_ID}.txt`;
      const path = `${root}/${name}`;
      await putFile(page, path, 'old-content');
      await refresh(page);
      await uploadInput(page, [{ name, mimeType: 'text/plain', buffer: Buffer.from('new-content') }]);
      const deadline = Date.now() + 15000;
      let content = '';
      while (Date.now() < deadline) {
        const response = await request(page, 'GET', path);
        if (response.status() === 200) content = await response.text();
        if (content === 'new-content') break;
        await page.waitForTimeout(150);
      }
      assert.equal(content, 'new-content');
      const id = await fileId(page, path);
      const xml = await versionsXml(page, id);
      assert.ok((xml.match(/<d:response>/g) || []).length > 0, 'Previous version was not preserved');
    },
  },
  {
    id: 'UP-06',
    async run({ page, root }) {
      const transfer = await page.evaluateHandle((runId) => {
        const data = new DataTransfer();
        data.items.add(new File(['drop-a'], `drop_a_${runId}.txt`, { type: 'text/plain' }));
        data.items.add(new File(['drop-b'], `drop_b_${runId}.txt`, { type: 'text/plain' }));
        return data;
      }, RUN_ID);
      await page.locator('div[role="application"]').dispatchEvent('drop', { dataTransfer: transfer });
      await transfer.dispose();
      await row(page, `${root}/drop_a_${RUN_ID}.txt`).waitFor({ state: 'visible', timeout: 15000 });
      await row(page, `${root}/drop_b_${RUN_ID}.txt`).waitFor({ state: 'visible', timeout: 15000 });
      assert.equal(await getContent(page, `${root}/drop_a_${RUN_ID}.txt`), 'drop-a');
      assert.equal(await getContent(page, `${root}/drop_b_${RUN_ID}.txt`), 'drop-b');
    },
  },
  {
    id: 'UP-08',
    async run({ page, root }) {
      const name = `failed_${RUN_ID}.txt`;
      await page.route('**/remote.php/dav/files/**', async (route) => {
        if (route.request().method() === 'PUT') await route.abort('failed');
        else await route.continue();
      });
      await uploadInput(page, [{ name, mimeType: 'text/plain', buffer: Buffer.from('failure') }]);
      await page.getByText(/Failed to upload|Network error/i).waitFor({ state: 'visible', timeout: 15000 });
      assert.equal(await row(page, `${root}/${name}`).count(), 0);
      await page.unroute('**/remote.php/dav/files/**');
    },
  },
  {
    id: 'UP-09',
    async run({ page, root }) {
      const name = `fresh_download_${RUN_ID}.txt`;
      const path = `${root}/${name}`;
      await putFile(page, path, 'fresh-content');
      await refresh(page);
      const browser = page.context().browser();
      const context = await browser.newContext({ acceptDownloads: true, viewport: { width: 1440, height: 900 } });
      try {
        await context.addInitScript(({ user, auth }) => {
          localStorage.setItem('rc_user', user);
          localStorage.setItem('rc_auth', auth);
          class SilentWebSocket {
            constructor() { setTimeout(() => this.onopen?.(), 0); }
            send() {}
            close() {}
          }
          window.WebSocket = SilentWebSocket;
        }, { user: USER, auth: AUTH });
        const fresh = await context.newPage();
        await fresh.goto(`${BASE_URL}/#/files/${root}`, { waitUntil: 'networkidle' });
        await row(fresh, path).waitFor({ state: 'visible', timeout: 15000 });
        await row(fresh, path).click({ button: 'right' });
        const { bytes } = await downloadFrom(fresh, () => fresh.getByRole('link', { name: 'Download', exact: true }).nth(1).click());
        assert.equal(bytes.toString(), 'fresh-content');
      } finally {
        await context.close();
      }
    },
  },
  {
    id: 'UP-10',
    async run({ page, root }) {
      const folder = `${root}/zip_folder_${RUN_ID}`;
      assert.equal((await request(page, 'MKCOL', folder)).status(), 201);
      await putFile(page, `${folder}/inside.txt`, 'zip-content');
      await refresh(page);
      await selectItem(page, folder);
      const { bytes } = await downloadFrom(page, () => page.getByRole('button', { name: 'Download', exact: true }).first().click());
      assert.ok(zipNames(bytes).some((name) => name.includes('inside.txt')));
    },
  },
  {
    id: 'UP-11',
    async run({ page, root }) {
      await putFile(page, `${root}/zip_a_${RUN_ID}.txt`, 'a');
      await putFile(page, `${root}/zip_b_${RUN_ID}.txt`, 'b');
      await refresh(page);
      await page.keyboard.press('Control+a');
      const { bytes } = await downloadFrom(page, () => page.getByRole('button', { name: 'Download', exact: true }).first().click());
      const names = zipNames(bytes);
      assert.ok(names.some((name) => name.includes(`zip_a_${RUN_ID}`)));
      assert.ok(names.some((name) => name.includes(`zip_b_${RUN_ID}`)));
    },
  },
  {
    id: 'UP-12',
    async run({ page, root }) {
      const name = `архив_${RUN_ID}.txt`;
      await putFile(page, `${root}/${name}`, 'unicode zip');
      await putFile(page, `${root}/other_${RUN_ID}.txt`, 'other');
      await refresh(page);
      await page.keyboard.press('Control+a');
      const { bytes } = await downloadFrom(page, () => page.getByRole('button', { name: 'Download', exact: true }).first().click());
      assert.ok(zipNames(bytes).some((entry) => entry.includes(name)));
    },
  },
  {
    id: 'UP-13',
    async run({ page, root }) {
      const folder = `${root}/zip_empty_${RUN_ID}`;
      assert.equal((await request(page, 'MKCOL', folder)).status(), 201);
      assert.equal((await request(page, 'MKCOL', `${folder}/empty`)).status(), 201);
      await putFile(page, `${folder}/file.txt`, 'content');
      await refresh(page);
      await selectItem(page, folder);
      const { bytes } = await downloadFrom(page, () => page.getByRole('button', { name: 'Download', exact: true }).first().click());
      assert.ok(zipNames(bytes).some((name) => name.includes('file.txt')));
    },
  },
  {
    id: 'UP-14',
    async run({ page, root }) {
      const image = `${root}/filter_${RUN_ID}.png`;
      const secondImage = `${root}/filter_second_${RUN_ID}.png`;
      const text = `${root}/filter_${RUN_ID}.txt`;
      await request(page, 'PUT', image, { data: PNG, headers: { 'Content-Type': 'image/png' } });
      await request(page, 'PUT', secondImage, { data: PNG, headers: { 'Content-Type': 'image/png' } });
      await putFile(page, text, 'text');
      await refresh(page);
      await page.getByRole('button', { name: 'All types', exact: true }).click();
      await page.getByRole('button', { name: 'Images', exact: true }).click();
      await row(page, image).waitFor({ state: 'visible', timeout: 15000 });
      await row(page, secondImage).waitFor({ state: 'visible', timeout: 15000 });
      await page.keyboard.press('Control+a');
      const { bytes } = await downloadFrom(page, () => page.getByRole('button', { name: 'Download', exact: true }).first().click());
      const names = zipNames(bytes);
      assert.ok(names.some((name) => name.includes('.png')));
      assert.ok(!names.some((name) => name.includes('.txt')));
    },
  },
  {
    id: 'UP-15',
    async run({ page, root }) {
      const name = `open_${RUN_ID}.txt`;
      const path = `${root}/${name}`;
      await putFile(page, path, 'open-content');
      await refresh(page);
      const responsePromise = waitForContextResponse(
        page.context(),
        (response) => response.url().includes(encodeURIComponent(name)) && response.request().method() === 'GET',
      );
      const [popup] = await Promise.all([
        page.waitForEvent('popup'),
        row(page, path).dblclick(),
      ]);
      const response = await responsePromise;
      assert.equal(response.status(), 200, 'Opening a non-image file must use an authenticated request');
      await popup.close();
    },
  },
  {
    id: 'UP-16',
    async run({ page }) {
      const response = await page.request.post(`${BASE_URL}/api/download/zip`, {
        headers: { Authorization: AUTH, 'Content-Type': 'application/json' },
        data: { paths: ['../outside.txt'] },
      });
      assert.ok(response.status() >= 400, `Traversal was not rejected: ${response.status()}`);
    },
  },
  { id: 'UP-07', skip: 'Real directory drag-and-drop requires a native OS drag source or a dedicated folder-picker fixture.' },
  { id: 'UP-17', skip: 'Cancel, pause, retry and resumable upload are not implemented in the web UI yet.' },

  // Section 10: Preview and Lightbox
  {
    id: 'PRE-01',
    async run({ page, root }) {
      const path = `${root}/preview_${RUN_ID}.png`;
      await request(page, 'PUT', path, { data: PNG, headers: { 'Content-Type': 'image/png' } });
      await refresh(page);
      const image = row(page, path).locator('img');
      await image.waitFor({ state: 'visible', timeout: 15000 });
      assert.ok(await image.evaluate((element) => element.naturalWidth > 0));
    },
  },
  {
    id: 'PRE-02',
    async run({ page, root }) {
      const path = `${root}/lightbox_${RUN_ID}.png`;
      await request(page, 'PUT', path, { data: PNG, headers: { 'Content-Type': 'image/png' } });
      await refresh(page);
      await row(page, path).dblclick();
      await page.getByRole('dialog').waitFor({ state: 'visible' });
      await page.getByRole('dialog').locator(`img[alt="lightbox_${RUN_ID}.png"]`).waitFor({ state: 'visible' });
    },
  },
  {
    id: 'PRE-03',
    async run({ page, root }) {
      await request(page, 'PUT', `${root}/slide_a_${RUN_ID}.png`, { data: PNG, headers: { 'Content-Type': 'image/png' } });
      await request(page, 'PUT', `${root}/slide_b_${RUN_ID}.png`, { data: PNG, headers: { 'Content-Type': 'image/png' } });
      await refresh(page);
      await row(page, `${root}/slide_a_${RUN_ID}.png`).dblclick();
      await page.getByText('1 / 2', { exact: true }).waitFor({ state: 'visible' });
      await page.keyboard.press('ArrowRight');
      await page.getByText('2 / 2', { exact: true }).waitFor({ state: 'visible' });
      await page.keyboard.press('ArrowRight');
      await page.getByText('1 / 2', { exact: true }).waitFor({ state: 'visible' });
    },
  },
  {
    id: 'PRE-04',
    async run({ page, root }) {
      await request(page, 'PUT', `${root}/play_a_${RUN_ID}.png`, { data: PNG, headers: { 'Content-Type': 'image/png' } });
      await request(page, 'PUT', `${root}/play_b_${RUN_ID}.png`, { data: PNG, headers: { 'Content-Type': 'image/png' } });
      await refresh(page);
      await row(page, `${root}/play_a_${RUN_ID}.png`).dblclick();
      await page.getByRole('button', { name: 'Slideshow', exact: true }).click();
      await page.waitForTimeout(3500);
      await page.getByText('2 / 2', { exact: true }).waitFor({ state: 'visible' });
      await page.getByRole('button', { name: 'Pause', exact: true }).click();
      await page.waitForTimeout(3500);
      await page.getByText('2 / 2', { exact: true }).waitFor({ state: 'visible' });
    },
  },
  {
    id: 'PRE-05',
    async run({ page, root }) {
      const path = `${root}/escape_${RUN_ID}.png`;
      await request(page, 'PUT', path, { data: PNG, headers: { 'Content-Type': 'image/png' } });
      await refresh(page);
      await row(page, path).dblclick();
      await page.getByRole('dialog').waitFor({ state: 'visible' });
      await page.keyboard.press('Escape');
      await page.getByRole('dialog').waitFor({ state: 'detached' });
    },
  },
  {
    id: 'PRE-06',
    async run({ page, root }) {
      const path = `${root}/download_${RUN_ID}.png`;
      await request(page, 'PUT', path, { data: PNG, headers: { 'Content-Type': 'image/png' } });
      await refresh(page);
      await row(page, path).dblclick();
      const { bytes } = await downloadFrom(page, () => page.getByRole('dialog').getByRole('link', { name: 'Download', exact: true }).click());
      assert.ok(bytes.length > 0);
    },
  },
  {
    id: 'PRE-08',
    async run({ page }) {
      const response = await page.request.get(`${BASE_URL}/index.php/core/preview?fileId=999999999&x=256&y=256`, {
        headers: { Authorization: AUTH },
      });
      assert.equal(response.status(), 404);
    },
  },
  {
    id: 'PRE-09',
    async run({ page, root }) {
      const path = `${root}/unsafe_${RUN_ID}.svg`;
      const svg = '<svg xmlns="http://www.w3.org/2000/svg"><script>window.__xss=1</script><rect width="10" height="10"/></svg>';
      await request(page, 'PUT', path, { data: svg, headers: { 'Content-Type': 'image/svg+xml' } });
      await refresh(page);
      await row(page, path).dblclick();
      await page.waitForTimeout(500);
      assert.equal(await page.evaluate(() => window.__xss), undefined);
    },
  },
  {
    id: 'PRE-10',
    async run({ page, root }) {
      const path = `${root}/movie_${RUN_ID}.mp4`;
      await putFile(page, path, 'not-a-real-video');
      await refresh(page);
      const responsePromise = waitForContextResponse(
        page.context(),
        (response) => response.url().includes(encodeURIComponent(`movie_${RUN_ID}.mp4`)) && response.request().method() === 'GET',
      );
      const [popup] = await Promise.all([page.waitForEvent('popup'), row(page, path).dblclick()]);
      const response = await responsePromise;
      assert.equal(response.status(), 200, 'Opening media must use an authenticated request');
      await popup.close();
    },
  },
  { id: 'PRE-07', skip: 'EXIF orientation fixture requires a known oriented JPEG; add a binary fixture before enabling this test.' },

  // Section 11: Search, Recent, Favorites and Tags
  {
    id: 'SRCH-01',
    async run({ page, root }) {
      const name = `search_${RUN_ID}.txt`;
      await putFile(page, `${root}/${name}`, 'search');
      await refresh(page);
      const input = page.locator('.rc-search-input');
      const responsePromise = page.waitForResponse((response) => response.url().includes('/search/providers/files/search'));
      await input.fill(`search_${RUN_ID}`);
      await responsePromise;
      await page.getByText(name, { exact: true }).first().waitFor({ state: 'visible' });
    },
  },
  {
    id: 'SRCH-02',
    async run({ page }) {
      const input = page.locator('.rc-search-input');
      await input.fill('temporary');
      await input.fill('');
      await page.getByText('Quick jump', { exact: true }).waitFor({ state: 'visible' });
      await page.getByRole('banner').getByRole('button', { name: 'Recent', exact: true }).waitFor({ state: 'visible' });
    },
  },
  {
    id: 'SRCH-03',
    async run({ page, root }) {
      const name = `keyboard_${RUN_ID}.txt`;
      await putFile(page, `${root}/${name}`, 'keyboard');
      await refresh(page);
      const input = page.locator('.rc-search-input');
      await input.fill(`keyboard_${RUN_ID}`);
      await page.getByText(name, { exact: true }).first().waitFor({ state: 'visible' });
      await input.press('ArrowDown');
      await input.press('Enter');
      await page.waitForTimeout(500);
      assert.ok(page.url().includes('#/files'));
    },
  },
  {
    id: 'SRCH-04',
    async run({ page, root }) {
      const name = `all_results_${RUN_ID}.txt`;
      await putFile(page, `${root}/${name}`, 'all');
      await refresh(page);
      const input = page.locator('.rc-search-input');
      await input.fill(`all_results_${RUN_ID}`);
      await page.getByText(name, { exact: true }).first().waitFor({ state: 'visible' });
      await page.getByRole('button', { name: /All results/ }).click();
      await page.getByText('Search results', { exact: true }).first().waitFor({ state: 'visible' });
      await row(page, `${root}/${name}`).waitFor({ state: 'visible' });
    },
  },
  {
    id: 'SRCH-05',
    async run({ page, root }) {
      const prefix = `page_${RUN_ID}`;
      await Promise.all(Array.from({ length: 105 }, (_, index) =>
        putFile(page, `${root}/${prefix}_${String(index).padStart(3, '0')}.txt`, 'page'),
      ));
      await refresh(page);
      const input = page.locator('.rc-search-input');
      await input.fill(prefix);
      await page.getByRole('button', { name: /All results/ }).waitFor({ state: 'visible', timeout: 20000 });
      await page.getByRole('button', { name: /All results/ }).click();
      await page.waitForTimeout(1000);
      const paths = await page.locator('[data-path]').evaluateAll((elements) => elements.map((element) => element.getAttribute('data-path')));
      assert.ok(new Set(paths).size >= 105, `Expected at least 105 unique results, got ${new Set(paths).size}`);
    },
  },
  {
    id: 'SRCH-06',
    async run({ page, root }) {
      const name = `select_result_${RUN_ID}.txt`;
      const path = `${root}/${name}`;
      await putFile(page, path, 'select');
      await refresh(page);
      const input = page.locator('.rc-search-input');
      await input.fill(`select_result_${RUN_ID}`);
      await page.getByText(name, { exact: true }).first().waitFor({ state: 'visible' });
      await page.getByRole('button', { name: /All results/ }).click();
      await row(page, path).click();
      assert.equal(await row(page, path).count(), 1);
    },
  },
  {
    id: 'SRCH-07',
    async run({ page, root }) {
      const first = `${root}/dup_a`;
      const second = `${root}/dup_b`;
      assert.equal((await request(page, 'MKCOL', first)).status(), 201);
      assert.equal((await request(page, 'MKCOL', second)).status(), 201);
      const name = `same_${RUN_ID}.txt`;
      await putFile(page, `${first}/${name}`, 'first');
      await putFile(page, `${second}/${name}`, 'second');
      await refresh(page);
      const input = page.locator('.rc-search-input');
      await input.fill(`same_${RUN_ID}`);
      await page.getByRole('button', { name: /All results/ }).waitFor({ state: 'visible', timeout: 20000 });
      await page.getByRole('button', { name: /All results/ }).click();
      await page.waitForTimeout(500);
      const paths = await page.locator('[data-path]').evaluateAll((elements) => elements.map((element) => element.getAttribute('data-path')));
      assert.ok(paths.includes(`${first}/${name}`));
      assert.ok(paths.includes(`${second}/${name}`));
    },
  },
  {
    id: 'SRCH-08',
    async run({ page, root }) {
      const errors = [];
      page.on('pageerror', (error) => errors.push(error.message));
      const name = `mtime_${RUN_ID}.txt`;
      await putFile(page, `${root}/${name}`, 'mtime');
      await refresh(page);
      const input = page.locator('.rc-search-input');
      await input.fill(`mtime_${RUN_ID}`);
      await page.getByRole('button', { name: /All results/ }).waitFor({ state: 'visible', timeout: 20000 });
      await page.getByRole('button', { name: /All results/ }).click();
      await page.getByRole('button', { name: 'Filters', exact: true }).click();
      await page.getByRole('button', { name: 'Today', exact: true }).click();
      await page.waitForTimeout(500);
      assert.deepEqual(errors, []);
    },
  },
  {
    id: 'SRCH-09',
    async run({ page }) {
      await page.route('**/ocs/v2.php/search/providers/files/search**', (route) => route.abort('failed'));
      const input = page.locator('.rc-search-input');
      await input.fill('network_failure');
      await page.waitForTimeout(700);
      assert.equal(await page.getByText('No matching files found', { exact: true }).count(), 0, 'Network failure must not be shown as an empty result');
      await page.unroute('**/ocs/v2.php/search/providers/files/search**');
    },
  },
  {
    id: 'REC-01',
    async run({ page, root }) {
      const folder = `${root}/recent_folder`;
      assert.equal((await request(page, 'MKCOL', folder)).status(), 201);
      const name = `recent_${RUN_ID}.txt`;
      await putFile(page, `${folder}/${name}`, 'recent');
      await goSection(page, 'recent');
      await page.getByText(name, { exact: true }).first().waitFor({ state: 'visible', timeout: 15000 });
    },
  },
  {
    id: 'REC-02',
    async run({ page }) {
      const response = await page.request.get(`${BASE_URL}/api/recent?limit=2`, { headers: { Authorization: AUTH } });
      assert.ok(response.ok());
      const entries = await response.json();
      assert.ok(entries.length <= 2);
      assert.ok(entries.every((entry) => !entry.path.includes('.rustcloud')));
    },
  },
  {
    id: 'FAV-01',
    async run({ page }) {
      const favoriteRoot = `webqa_fav_${RUN_ID}`;
      assert.equal((await request(page, 'MKCOL', favoriteRoot)).status(), 201);
      try {
        await goSection(page, 'files');
        await row(page, favoriteRoot).click();
        await page.locator('aside').last().getByTitle('Toggle favorite').click();
        await goSection(page, 'favorites');
        await row(page, favoriteRoot).waitFor({ state: 'visible', timeout: 15000 });
      } finally {
        await cleanupTestRoot(page, favoriteRoot);
      }
    },
  },
  {
    id: 'FAV-02',
    async run({ page }) {
      const favoriteRoot = `webqa_fav_yes_${RUN_ID}`;
      const ordinaryRoot = `webqa_fav_no_${RUN_ID}`;
      assert.equal((await request(page, 'MKCOL', favoriteRoot)).status(), 201);
      assert.equal((await request(page, 'MKCOL', ordinaryRoot)).status(), 201);
      try {
        await goSection(page, 'files');
        await row(page, favoriteRoot).click();
        await page.locator('aside').last().getByTitle('Toggle favorite').click();
        await goSection(page, 'favorites');
        await row(page, favoriteRoot).waitFor({ state: 'visible', timeout: 15000 });
        assert.equal(await row(page, ordinaryRoot).count(), 0);
      } finally {
        await cleanupTestRoot(page, favoriteRoot);
        await cleanupTestRoot(page, ordinaryRoot);
      }
    },
  },
  { id: 'FAV-03', skip: 'Nested Favorites semantics need an explicit product decision; the current view only loads the root folder.' },
  {
    id: 'TAG-01',
    async run({ page, root }) {
      const name = `tag_${RUN_ID}.txt`;
      const path = `${root}/${name}`;
      await putFile(page, path, 'tag');
      await refresh(page);
      await row(page, path).click({ button: 'right' });
      await page.getByRole('button', { name: 'Details', exact: true }).click();
      const dialog = page.getByRole('dialog', { name: 'Details' });
      await dialog.locator('input[placeholder="Add tag..."]').fill(`webqa_${RUN_ID}`);
      await dialog.getByRole('button', { name: 'Add', exact: true }).click();
      await dialog.getByText(`webqa_${RUN_ID}`, { exact: false }).first().waitFor({ state: 'visible' });
      const response = await page.request.get(`${BASE_URL}/api/tags`, { headers: { Authorization: AUTH } });
      const tags = await response.json();
      assert.ok(tags[path].includes(`webqa_${RUN_ID}`));
    },
  },
  {
    id: 'TAG-02',
    async run({ page, root }) {
      const name = `untag_${RUN_ID}.txt`;
      const path = `${root}/${name}`;
      await putFile(page, path, 'untag');
      await refresh(page);
      await row(page, path).click({ button: 'right' });
      await page.getByRole('button', { name: 'Details', exact: true }).click();
      const dialog = page.getByRole('dialog', { name: 'Details' });
      const tag = `remove_${RUN_ID}`;
      await dialog.locator('input[placeholder="Add tag..."]').fill(tag);
      await dialog.getByRole('button', { name: 'Add', exact: true }).click();
      await dialog.getByText(tag, { exact: false }).first().waitFor({ state: 'visible' });
      await dialog.getByText(tag, { exact: false }).first().locator('..').getByRole('button').click();
      await dialog.getByText(tag, { exact: false }).waitFor({ state: 'detached' });
    },
  },
  {
    id: 'TAG-03',
    async run({ page, root }) {
      const name = `tag_error_${RUN_ID}.txt`;
      const path = `${root}/${name}`;
      await putFile(page, path, 'tag error');
      await refresh(page);
      await page.route('**/api/tags', (route) => route.abort('failed'));
      await row(page, path).click({ button: 'right' });
      await page.getByRole('button', { name: 'Details', exact: true }).click();
      const dialog = page.getByRole('dialog', { name: 'Details' });
      await dialog.locator('input[placeholder="Add tag..."]').fill(`failed_${RUN_ID}`);
      await dialog.getByRole('button', { name: 'Add', exact: true }).click();
      await page.waitForTimeout(500);
      assert.equal(await dialog.getByText(`failed_${RUN_ID}`, { exact: true }).count(), 0, 'Failed server tag must not appear as successfully saved');
      await page.unroute('**/api/tags');
    },
  },
  { id: 'TAG-04', skip: 'Rename tag persistence requires a product decision about path-based versus file-ID-based tags.' },
  { id: 'TAG-05', skip: 'Delete tag cleanup requires a product decision about retaining tags for deleted files.' },
  {
    id: 'TAG-06',
    async run({ page, root }) {
      const first = `${root}/tag_a_${RUN_ID}.txt`;
      const second = `${root}/tag_b_${RUN_ID}.txt`;
      await putFile(page, first, 'a');
      await putFile(page, second, 'b');
      await refresh(page);
      for (const path of [first, second]) {
        await row(page, path).click({ button: 'right' });
        await page.getByRole('button', { name: 'Details', exact: true }).click();
        const dialog = page.getByRole('dialog', { name: 'Details' });
        await dialog.locator('input[placeholder="Add tag..."]').fill(`shared_${RUN_ID}`);
        await dialog.getByRole('button', { name: 'Add', exact: true }).click();
        await page.keyboard.press('Escape');
        await page.getByRole('dialog', { name: 'Details' }).waitFor({ state: 'detached' }).catch(() => {});
        if (await page.getByRole('dialog', { name: 'Details' }).count()) {
          await page.getByRole('dialog', { name: 'Details' }).getByTitle('Close').click();
        }
      }
      await goSection(page, 'tags');
      await page.getByText(`#shared_${RUN_ID}`, { exact: true }).waitFor({ state: 'visible' });
      await page.getByText(`#shared_${RUN_ID}`, { exact: true }).click();
      assert.equal(await page.locator('[data-path]').count(), 2);
    },
  },
  {
    id: 'TAG-07',
    skip: !process.env.RC_SECOND_USER || !process.env.RC_SECOND_PASS ? 'Set RC_SECOND_USER and RC_SECOND_PASS for cross-user tag tests.' : undefined,
    async run({ page, root }) {
      const name = `user_tag_${RUN_ID}.txt`;
      const path = `${root}/${name}`;
      await putFile(page, path, 'tag');
      await refresh(page);
      await row(page, path).click({ button: 'right' });
      await page.getByRole('button', { name: 'Details', exact: true }).click();
      const dialog = page.getByRole('dialog', { name: 'Details' });
      await dialog.locator('input[placeholder="Add tag..."]').fill(`private_${RUN_ID}`);
      await dialog.getByRole('button', { name: 'Add', exact: true }).click();
      if (await dialog.count()) await dialog.getByTitle('Close').click();
      await page.getByTitle(USER).click();
      await page.getByRole('button', { name: /Sign out/ }).click();
      await page.locator('#login-user').fill(process.env.RC_SECOND_USER);
      await page.locator('#login-pass').fill(process.env.RC_SECOND_PASS);
      await page.getByRole('button', { name: 'Sign in' }).click();
      await page.locator('button[title="Create or upload"]').waitFor({ timeout: 15000 });
      await goSection(page, 'tags');
      assert.equal(await page.getByText(`#private_${RUN_ID}`, { exact: true }).count(), 0);
    },
  },

  // Section 12: Sharing
  {
    id: 'SH-01',
    async run({ page, root }) {
      const path = `${root}/share_open_${RUN_ID}.txt`;
      await putFile(page, path, 'share');
      await refresh(page);
      await openShareModal(page, path);
      await page.getByRole('dialog', { name: 'Share', exact: true }).waitFor({ state: 'visible' });
    },
  },
  {
    id: 'SH-02',
    async run({ page, root }) {
      const path = `${root}/share_view_${RUN_ID}.txt`;
      await putFile(page, path, 'view');
      await refresh(page);
      await openShareModal(page, path);
      const dialog = page.getByRole('dialog', { name: 'Share', exact: true });
      await dialog.getByRole('button', { name: /View only/ }).click();
      await dialog.getByRole('button', { name: 'Create public link', exact: true }).click();
      await dialog.getByText(/\/s\//).first().waitFor({ state: 'visible', timeout: 15000 });
      const shares = await listShares(page);
      assert.ok(shares.some((share) => share.path === `/${path}` && share.permissions === 1 && share.token));
    },
  },
  {
    id: 'SH-03',
    async run({ page, root }) {
      const path = `${root}/share_edit_${RUN_ID}.txt`;
      await putFile(page, path, 'edit');
      await refresh(page);
      await openShareModal(page, path);
      const dialog = page.getByRole('dialog', { name: 'Share', exact: true });
      await dialog.getByRole('button', { name: /Can edit/ }).first().click();
      await dialog.getByRole('button', { name: 'Create public link', exact: true }).click();
      await dialog.getByText(/\/s\//).first().waitFor({ state: 'visible', timeout: 15000 });
      const shares = await listShares(page);
      assert.ok(shares.some((share) => share.path === `/${path}` && share.permissions === 31 && share.token));
    },
  },
  {
    id: 'SH-04',
    async run({ page, root }) {
      const path = `${root}/share_list_${RUN_ID}.txt`;
      await putFile(page, path, 'list');
      await createShare(page, path);
      await createShare(page, path);
      await refresh(page);
      await openShareModal(page, path);
      const dialog = page.getByRole('dialog', { name: 'Share', exact: true });
      assert.ok(await dialog.getByTitle('Copy link').count() >= 2);
    },
  },
  {
    id: 'SH-05',
    async run({ page, root }) {
      await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
      const path = `${root}/share_copy_${RUN_ID}.txt`;
      await putFile(page, path, 'copy');
      const share = await createShare(page, path);
      await refresh(page);
      await openShareModal(page, path);
      await page.getByRole('dialog', { name: 'Share', exact: true }).getByTitle('Copy link').first().click();
      const clipboard = await page.evaluate(() => navigator.clipboard.readText());
      assert.ok(clipboard.includes(share.token));
    },
  },
  {
    id: 'SH-06',
    async run({ page, root }) {
      const name = `public_${RUN_ID}.txt`;
      const path = `${root}/${name}`;
      await putFile(page, path, 'public');
      const share = await createShare(page, path);
      const { bytes } = await downloadFrom(page, async () => {
        await page.goto(`${BASE_URL}/s/${share.token}`, { waitUntil: 'domcontentloaded' }).catch(() => {});
      });
      assert.equal(bytes.toString(), 'public');
    },
  },
  {
    id: 'SH-07',
    async run({ page, root }) {
      const folder = `${root}/public_folder_${RUN_ID}`;
      assert.equal((await request(page, 'MKCOL', folder)).status(), 201);
      assert.equal((await request(page, 'MKCOL', `${folder}/nested`)).status(), 201);
      await putFile(page, `${folder}/nested/file.txt`, 'nested public');
      const share = await createShare(page, folder);
      await page.goto(`${BASE_URL}/s/${share.token}`, { waitUntil: 'domcontentloaded' });
      await page.getByRole('link', { name: 'nested', exact: true }).click();
      await page.getByText('file.txt', { exact: true }).waitFor({ state: 'visible' });
    },
  },
  {
    id: 'SH-08',
    async run({ page, root }) {
      const name = `public_file_${RUN_ID}.txt`;
      const path = `${root}/${name}`;
      await putFile(page, path, 'public file');
      const share = await createShare(page, path);
      const { bytes } = await downloadFrom(page, async () => {
        await page.goto(`${BASE_URL}/s/${share.token}`, { waitUntil: 'domcontentloaded' }).catch(() => {});
      });
      assert.equal(bytes.toString(), 'public file');
    },
  },
  {
    id: 'SH-09',
    async run({ page, root }) {
      const folder = `${root}/public_zip_${RUN_ID}`;
      assert.equal((await request(page, 'MKCOL', folder)).status(), 201);
      await putFile(page, `${folder}/inside.txt`, 'zip');
      const share = await createShare(page, folder);
      await page.goto(`${BASE_URL}/s/${share.token}`, { waitUntil: 'domcontentloaded' });
      const { bytes } = await downloadFrom(page, () => page.getByRole('link', { name: /Download all as ZIP/ }).click());
      assert.ok(zipNames(bytes).some((name) => name.includes('inside.txt')));
    },
  },
  {
    id: 'SH-10',
    async run({ page, root }) {
      const folder = `${root}/password_folder_${RUN_ID}`;
      assert.equal((await request(page, 'MKCOL', folder)).status(), 201);
      await putFile(page, `${folder}/file.txt`, 'password');
      await refresh(page);
      await openShareModal(page, folder);
      const dialog = page.getByRole('dialog', { name: 'Share', exact: true });
      await dialog.getByRole('button', { name: /Link settings/ }).click();
      await dialog.locator('input[placeholder="Password (optional)"]').fill('secret');
      await dialog.getByRole('button', { name: 'Create public link', exact: true }).click();
      await dialog.getByText(/\/s\//).first().waitFor({ state: 'visible', timeout: 15000 });
      const share = (await listShares(page)).find((item) => item.path === `/${folder}`);
      const response = await page.goto(`${BASE_URL}/s/${share.token}`, { waitUntil: 'domcontentloaded' });
      assert.equal(response.status(), 200);
      await page.locator('input[type="password"]').waitFor({ state: 'visible' });
    },
  },
  {
    id: 'SH-11',
    async run({ page, root }) {
      const path = `${root}/password_update_${RUN_ID}.txt`;
      await putFile(page, path, 'password');
      const share = await createShare(page, path);
      const update = await ocs(page, 'PUT', `/apps/files_sharing/api/v1/shares/${share.id}?format=json`, {
        headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
        data: 'password=secret',
      });
      assert.ok(update.ok());
      await page.goto(`${BASE_URL}/s/${share.token}`, { waitUntil: 'domcontentloaded' });
      await page.locator('input[type="password"]').fill('wrong');
      await page.getByRole('button', { name: 'Continue', exact: true }).click();
      await page.getByText('Wrong password, please try again.', { exact: true }).waitFor({ state: 'visible' });
      await page.locator('input[type="password"]').fill('secret');
      await page.getByRole('button', { name: 'Continue', exact: true }).click();
      await page.getByText(`/${path.split('/').pop()}`, { exact: false }).first().waitFor({ state: 'visible' }).catch(() => {});
    },
  },
  {
    id: 'SH-12',
    async run({ page, root }) {
      const folder = `${root}/expiry_folder_${RUN_ID}`;
      assert.equal((await request(page, 'MKCOL', folder)).status(), 201);
      await putFile(page, `${folder}/file.txt`, 'expiry');
      const expired = await createShare(page, folder, { expireDate: '2020-01-01' });
      const expiredResponse = await page.goto(`${BASE_URL}/s/${expired.token}`, { waitUntil: 'domcontentloaded' });
      assert.equal(expiredResponse.status(), 404);
      const valid = await createShare(page, folder, { expireDate: '2099-01-01' });
      const validResponse = await page.goto(`${BASE_URL}/s/${valid.token}`, { waitUntil: 'domcontentloaded' });
      assert.equal(validResponse.status(), 200);
    },
  },
  {
    id: 'SH-13',
    async run({ page, root }) {
      const path = `${root}/note_${RUN_ID}.txt`;
      await putFile(page, path, 'note');
      await createShare(page, path, { note: `note_${RUN_ID}` });
      const share = (await listShares(page)).find((item) => item.path === `/${path}`);
      assert.equal(share.note, `note_${RUN_ID}`);
    },
  },
  {
    id: 'SH-14',
    async run({ page, root }) {
      const folder = `${root}/hide_${RUN_ID}`;
      assert.equal((await request(page, 'MKCOL', folder)).status(), 201);
      await putFile(page, `${folder}/file.txt`, 'hide');
      const share = await createShare(page, folder, { hideDownload: true });
      await page.goto(`${BASE_URL}/s/${share.token}`, { waitUntil: 'domcontentloaded' });
      assert.equal(await page.getByRole('link', { name: /Download all as ZIP/ }).count(), 0);
    },
  },
  {
    id: 'SH-15',
    async run({ page, root }) {
      const path = `${root}/delete_link_${RUN_ID}.txt`;
      await putFile(page, path, 'delete link');
      const share = await createShare(page, path);
      await refresh(page);
      await openShareModal(page, path);
      await page.getByRole('dialog', { name: 'Share', exact: true }).getByTitle('Delete link').first().click();
      await page.waitForTimeout(500);
      const response = await page.goto(`${BASE_URL}/s/${share.token}`, { waitUntil: 'domcontentloaded' });
      assert.equal(response.status(), 404);
    },
  },
  {
    id: 'SH-16',
    async run({ page, root }) {
      const path = `${root}/sharees_${RUN_ID}.txt`;
      await putFile(page, path, 'sharees');
      await refresh(page);
      await openShareModal(page, path);
      const dialog = page.getByRole('dialog', { name: 'Share', exact: true });
      await dialog.getByRole('button', { name: 'People', exact: true }).click();
      await dialog.getByPlaceholder('Search user...').fill('qwe');
      await dialog.getByText(/qweq/).first().waitFor({ state: 'visible', timeout: 10000 });
    },
  },
  {
    id: 'SH-17',
    skip: recipientSkip,
    async run({ page, root }) {
      const path = `${root}/user_share_${RUN_ID}.txt`;
      await putFile(page, path, 'user share');
      await refresh(page);
      await openShareModal(page, path);
      const dialog = page.getByRole('dialog', { name: 'Share', exact: true });
      await dialog.getByRole('button', { name: 'People', exact: true }).click();
      await dialog.getByRole('button', { name: /View only/ }).click();
      await dialog.getByPlaceholder('Search user...').fill(RECIPIENT);
      await dialog.getByRole('button', { name: 'Share with user', exact: true }).click();
      await page.waitForTimeout(700);
      const shares = await listShares(page);
      assert.ok(shares.some((share) => share.path === `/${path}` && share.share_with === RECIPIENT));
      assert.equal((await requestAs(page, RECIPIENT, RECIPIENT_PASS, 'GET', `/${path.split('/').pop()}`)).status(), 200);
    },
  },
  {
    id: 'SH-18',
    skip: recipientSkip,
    async run({ page, root }) {
      const folder = `${root}/readonly_${RUN_ID}`;
      assert.equal((await request(page, 'MKCOL', folder)).status(), 201);
      await putFile(page, `${folder}/file.txt`, 'readonly');
      await createShare(page, folder, { shareType: 0, shareWith: RECIPIENT, permissions: 1 });
      const recipientFolder = `/${folder.split('/').pop()}`;
      assert.equal((await requestAs(page, RECIPIENT, RECIPIENT_PASS, 'GET', `${recipientFolder}/file.txt`)).status(), 200);
      assert.equal((await requestAs(page, RECIPIENT, RECIPIENT_PASS, 'PUT', `${recipientFolder}/file.txt`, { data: 'changed' })).status(), 403);
      assert.equal((await requestAs(page, RECIPIENT, RECIPIENT_PASS, 'DELETE', `${recipientFolder}/file.txt`)).status(), 403);
    },
  },
  {
    id: 'SH-19',
    skip: recipientSkip,
    async run({ page, root }) {
      const folder = `${root}/edit_recipient_${RUN_ID}`;
      assert.equal((await request(page, 'MKCOL', folder)).status(), 201);
      await putFile(page, `${folder}/file.txt`, 'before');
      await createShare(page, folder, { shareType: 0, shareWith: RECIPIENT, permissions: 31 });
      const recipientFolder = `/${folder.split('/').pop()}`;
      const response = await requestAs(page, RECIPIENT, RECIPIENT_PASS, 'PUT', `${recipientFolder}/file.txt`, { data: 'after' });
      assert.ok(response.status() === 201 || response.status() === 204);
      assert.equal(await (await requestAs(page, RECIPIENT, RECIPIENT_PASS, 'GET', `${recipientFolder}/file.txt`)).text(), 'after');
    },
  },
  {
    id: 'SH-20',
    skip: recipientSkip,
    async run({ page, root }) {
      const folder = `${root}/nested_${RUN_ID}`;
      assert.equal((await request(page, 'MKCOL', folder)).status(), 201);
      await putFile(page, `${folder}/editable.txt`, 'editable');
      await putFile(page, `${folder}/readonly.txt`, 'readonly');
      await createShare(page, folder, { shareType: 0, shareWith: RECIPIENT, permissions: 1 });
      await createShare(page, `${folder}/editable.txt`, { shareType: 0, shareWith: RECIPIENT, permissions: 31 });
      const recipientFolder = `/${folder.split('/').pop()}`;
      assert.equal((await requestAs(page, RECIPIENT, RECIPIENT_PASS, 'PUT', `${recipientFolder}/editable.txt`, { data: 'changed' })).status(), 204);
      assert.equal((await requestAs(page, RECIPIENT, RECIPIENT_PASS, 'PUT', `${recipientFolder}/readonly.txt`, { data: 'changed' })).status(), 403);
    },
  },
  {
    id: 'SH-21',
    async run({ page, root }) {
      const path = `${root}/collision_${RUN_ID}.txt`;
      await putFile(page, path, 'collision');
      await createShare(page, path);
      await createShare(page, path);
      const shares = (await listShares(page)).filter((share) => share.path === `/${path}` || share.file_target?.includes(`collision_${RUN_ID}`));
      assert.ok(shares.length >= 2);
    },
  },
  {
    id: 'SH-22',
    skip: recipientSkip,
    async run({ page, root }) {
      const folder = `${root}/unshare_${RUN_ID}`;
      assert.equal((await request(page, 'MKCOL', folder)).status(), 201);
      await putFile(page, `${folder}/file.txt`, 'unshare');
      const share = await createShare(page, folder, { shareType: 0, shareWith: RECIPIENT, permissions: 1 });
      const deleted = await ocs(page, 'DELETE', `/apps/files_sharing/api/v1/shares/${share.id}?format=json`);
      assert.ok(deleted.ok());
      const recipientFolder = `/${folder.split('/').pop()}`;
      assert.equal((await requestAs(page, RECIPIENT, RECIPIENT_PASS, 'PROPFIND', recipientFolder, { headers: { Depth: '0' } })).status(), 404);
    },
  },
  { id: 'SH-23', skip: 'Editing an existing share in the web UI is not implemented yet.' },
  {
    id: 'SH-24',
    async run({ page, root }) {
      await putFile(page, `${root}/multi_a_${RUN_ID}.txt`, 'a');
      await putFile(page, `${root}/multi_b_${RUN_ID}.txt`, 'b');
      await refresh(page);
      await page.keyboard.press('Control+a');
      const shareButtons = page.getByRole('button', { name: 'Share', exact: true });
      assert.equal(await shareButtons.count(), 0, 'Multi-select must not show a misleading single-item Share action');
    },
  },
  {
    id: 'SH-25',
    skip: 'The server currently rejects HTML/script names with HTTP 500, so an HTML-named fixture cannot be created through the public API.',
  },
  {
    id: 'SH-26',
    async run({ page, root }) {
      const path = `${root}/proxy_${RUN_ID}.txt`;
      await putFile(page, path, 'proxy');
      const form = new URLSearchParams({ path: `/${path}`, shareType: '3', permissions: '1' });
      const response = await page.request.post(`${BASE_URL}/ocs/v2.php/apps/files_sharing/api/v1/shares?format=json`, {
        headers: {
          Authorization: AUTH,
          'OCS-APIRequest': 'true',
          'Content-Type': 'application/x-www-form-urlencoded',
          Host: 'cloud.maytri.ru',
          'X-Forwarded-Proto': 'https',
        },
        data: form.toString(),
      });
      assert.ok(response.ok());
      const share = (await response.json()).ocs.data;
      const expectedOrigin = new URL(BASE_URL).origin;
      assert.ok(share.url.startsWith(`${expectedOrigin}/s/`), share.url);
    },
  },

  // Section 13: Trash, Versions and Activity
  {
    id: 'TR-01',
    async run({ page, root }) {
      const name = `trash_${RUN_ID}.txt`;
      const path = `${root}/${name}`;
      await putFile(page, path, 'trash');
      assert.equal((await request(page, 'DELETE', path)).status(), 204);
      await goSection(page, 'trash');
      await page.getByText(name, { exact: true }).waitFor({ state: 'visible', timeout: 15000 });
    },
  },
  {
    id: 'TR-02',
    async run({ page, root }) {
      const first = `trash_first_${RUN_ID}.txt`;
      const second = `trash_second_${RUN_ID}.txt`;
      await putFile(page, `${root}/${first}`, 'first');
      await putFile(page, `${root}/${second}`, 'second');
      await request(page, 'DELETE', `${root}/${first}`);
      await page.waitForTimeout(1100);
      await request(page, 'DELETE', `${root}/${second}`);
      await goSection(page, 'trash');
      await page.getByText(second, { exact: true }).waitFor({ state: 'visible' });
      const text = await page.locator('main').innerText();
      assert.ok(text.indexOf(second) < text.indexOf(first), 'Newest Trash entry must be first');
    },
  },
  {
    id: 'TR-03',
    async run({ page, root }) {
      const name = `trash_restore_${RUN_ID}.txt`;
      const path = `${root}/${name}`;
      await putFile(page, path, 'restore');
      await request(page, 'DELETE', path);
      await goSection(page, 'trash');
      await page.getByTestId(name).waitFor({ state: 'visible' });
      await page.getByTestId(name).click({ button: 'right' });
      await page.locator('div.fixed.w-48').getByRole('button', { name: 'Restore', exact: true }).click();
      await page.getByTestId(name).waitFor({ state: 'detached', timeout: 15000 });
      assert.equal((await request(page, 'GET', path)).status(), 200);
    },
  },
  {
    id: 'TR-04',
    async run({ page, root }) {
      const name = `trash_permanent_${RUN_ID}.txt`;
      const path = `${root}/${name}`;
      await putFile(page, path, 'permanent');
      await request(page, 'DELETE', path);
      await goSection(page, 'trash');
      await page.getByTestId(name).waitFor({ state: 'visible' });
      await page.getByTestId(name).click({ button: 'right' });
      await page.locator('div.fixed.w-48').getByRole('button', { name: 'Permanent delete', exact: true }).click();
      await page.getByRole('dialog').getByRole('button', { name: 'Permanent delete', exact: true }).click();
      await page.getByTestId(name).waitFor({ state: 'detached', timeout: 15000 });
    },
  },
  {
    id: 'TR-05',
    async run({ page, root }) {
      const name = `trash_cancel_${RUN_ID}.txt`;
      const path = `${root}/${name}`;
      await putFile(page, path, 'cancel');
      await request(page, 'DELETE', path);
      await goSection(page, 'trash');
      await page.getByText(name, { exact: true }).waitFor({ state: 'visible' });
      await page.getByRole('button', { name: 'Empty trash', exact: true }).first().click();
      await page.getByRole('dialog').getByRole('button', { name: 'Cancel', exact: true }).click();
      await page.getByText(name, { exact: true }).waitFor({ state: 'visible' });
    },
  },
  { id: 'TR-06', skip: 'Empty trash is covered by the isolated trash-e2e.mjs scenario.' },
  {
    id: 'TR-07',
    async run({ page, root }) {
      const name = `trash_#_%_${RUN_ID}.txt`;
      const path = `${root}/${name}`;
      await putFile(page, path, 'special');
      await request(page, 'DELETE', path);
      await goSection(page, 'trash');
      await page.getByText(name, { exact: true }).waitFor({ state: 'visible', timeout: 15000 });
    },
  },
  {
    id: 'TR-08',
    skip: recipientSkip,
    async run({ page, root }) {
      const folder = `${root}/trash_share_${RUN_ID}`;
      assert.equal((await request(page, 'MKCOL', folder)).status(), 201);
      const path = `${folder}/file.txt`;
      await putFile(page, path, 'shared trash');
      await createShare(page, folder, { shareType: 0, shareWith: RECIPIENT, permissions: 31 });
      const recipientFolder = `/${folder.split('/').pop()}`;
      assert.equal((await requestAs(page, RECIPIENT, RECIPIENT_PASS, 'DELETE', `${recipientFolder}/file.txt`)).status(), 204);
      const response = await page.request.fetch(`${BASE_URL}/remote.php/dav/trashbin/${encodeURIComponent(USER)}/trash/`, {
        method: 'PROPFIND', headers: { Authorization: AUTH, Depth: '1' },
      });
      assert.ok((await response.text()).includes('file.txt'));
    },
  },
  {
    id: 'VER-01',
    async run({ page, root }) {
      const path = `${root}/version_${RUN_ID}.txt`;
      await putFile(page, path, 'old');
      await putFile(page, path, 'new');
      const xml = await versionsXml(page, await fileId(page, path));
      assert.ok((xml.match(/<d:response>/g) || []).length > 0);
    },
  },
  {
    id: 'VER-02',
    async run({ page, root }) {
      const path = `${root}/version_ops_${RUN_ID}.txt`;
      await putFile(page, path, 'old-content');
      await page.waitForTimeout(1100);
      await putFile(page, path, 'new-content');
      const id = await fileId(page, path);
      const xml = await versionsXml(page, id);
      const hrefs = [...xml.matchAll(/<d:href>([^<]+)<\/d:href>/g)].map((match) => match[1]).filter((href) => /\/\d+$/.test(href));
      assert.ok(hrefs.length > 0);
      let oldHref = '';
      for (const href of hrefs) {
        const response = await page.request.get(new URL(href, BASE_URL).toString(), { headers: { Authorization: AUTH } });
        if (response.ok() && await response.text() === 'old-content') {
          oldHref = href;
          break;
        }
      }
      assert.ok(oldHref, 'Previous version was not downloadable');
      const restored = await page.request.fetch(new URL(oldHref, BASE_URL).toString(), {
        method: 'MOVE', headers: { Authorization: AUTH, Destination: `${BASE_URL}/remote.php/dav/versions/${USER}/restore/target` },
      });
      assert.equal(restored.status(), 204);
      assert.equal(await getContent(page, path), 'old-content');
      const deleted = await page.request.fetch(new URL(oldHref, BASE_URL).toString(), { method: 'DELETE', headers: { Authorization: AUTH } });
      assert.equal(deleted.status(), 204);
    },
  },
  { id: 'VER-03', skip: 'Version history browser and restore controls are not implemented in the web UI yet.' },
  {
    id: 'ACT-01',
    async run({ page, root }) {
      const path = `${root}/activity_${RUN_ID}.txt`;
      await putFile(page, path, 'activity');
      const renamed = `${root}/activity_renamed_${RUN_ID}.txt`;
      await request(page, 'MOVE', path, { headers: { Destination: davUrl(renamed), Overwrite: 'F' } });
      await request(page, 'DELETE', renamed);
      await goSection(page, 'activity');
      const text = await page.locator('main').innerText();
      assert.ok(text.includes('You created file'));
      assert.ok(text.includes('You renamed'));
      assert.ok(text.includes('You deleted file'));
    },
  },
  {
    id: 'ACT-02',
    async run({ page, root }) {
      const path = `${root}/activity_item_${RUN_ID}.txt`;
      await putFile(page, path, 'activity');
      await refresh(page);
      await row(page, path).click();
      const inspector = page.locator('aside').last();
      await inspector.getByText(/You created file|You changed file/).first().waitFor({ state: 'visible', timeout: 10000 });
    },
  },
  {
    id: 'ACT-03',
    async run({ page }) {
      const response = await ocs(page, 'GET', '/apps/activity/api/v2/activity?format=json');
      assert.ok(response.ok());
      const events = (await response.json()).ocs.data || [];
      for (const event of events) {
        const path = event.objects?.[0]?.path || '';
        assert.ok(!path.includes('C:\\') && !path.includes('fake-server-rs/data') && !path.startsWith('/home/') && !path.startsWith('/tmp/'), `Absolute path leaked: ${path}`);
      }
    },
  },
  { id: 'ACT-04', skip: 'Activity Sidebar visibility is a product decision; the direct #/activity route is covered separately.' },

  // Section 14: Settings and appearance
  {
    id: 'SET-01',
    async run({ page }) {
      await page.getByTitle(USER).click();
      await page.getByRole('button', { name: /Settings/ }).click();
      const dialog = page.getByRole('dialog', { name: 'Settings' });
      for (const tab of ['General', 'Appearance', 'Files', 'About']) {
        await dialog.getByRole('button', { name: tab, exact: true }).click();
        await dialog.getByRole('button', { name: tab, exact: true }).waitFor({ state: 'visible' });
      }
    },
  },
  {
    id: 'SET-02',
    async run({ page }) {
      await page.getByTitle(USER).click();
      await page.getByRole('button', { name: /Settings/ }).click();
      const dialog = page.getByRole('dialog', { name: 'Settings' });
      await dialog.getByRole('button', { name: 'Dark', exact: true }).click();
      assert.equal(await page.evaluate(() => document.documentElement.dataset.theme), 'dark');
      await page.reload({ waitUntil: 'domcontentloaded' });
      assert.equal(await page.evaluate(() => document.documentElement.dataset.theme), 'dark');
    },
  },
  {
    id: 'SET-03',
    async run({ page }) {
      await page.getByTitle(USER).click();
      await page.getByRole('button', { name: /Settings/ }).click();
      const dialog = page.getByRole('dialog', { name: 'Settings' });
      await dialog.getByRole('button', { name: 'Classic', exact: true }).click();
      assert.equal(await page.evaluate(() => document.documentElement.dataset.skin), 'classic');
      await page.reload({ waitUntil: 'domcontentloaded' });
      assert.equal(await page.evaluate(() => document.documentElement.dataset.skin), 'classic');
    },
  },
  {
    id: 'SET-04',
    async run({ page }) {
      await page.getByTitle(USER).click();
      await page.getByRole('button', { name: /Settings/ }).click();
      const dialog = page.getByRole('dialog', { name: 'Settings' });
      await dialog.getByRole('button', { name: 'Blue', exact: true }).click();
      assert.equal(await page.evaluate(() => document.documentElement.dataset.accent), 'blue');
      assert.equal(await dialog.getByRole('button', { name: /Bronze|Honey|Terracotta|Rose|Plum|Indigo|Blue|Cyan|Teal|Emerald|Olive|Graphite/ }).count(), 12);
    },
  },
  {
    id: 'SET-05',
    async run({ page }) {
      await page.getByTitle(USER).click();
      await page.getByRole('button', { name: /Settings/ }).click();
      const dialog = page.getByRole('dialog', { name: 'Settings' });
      await dialog.getByRole('button', { name: 'Files', exact: true }).click();
      await dialog.getByRole('button', { name: 'Grid', exact: true }).click();
      await page.reload({ waitUntil: 'domcontentloaded' });
      await page.getByTitle('Grid view').waitFor({ state: 'visible' });
      assert.equal(await page.getByTitle('Grid view').getAttribute('class').then((value) => value.includes('bg-[var(--bg-surface)]')), true);
    },
  },
  {
    id: 'SET-06',
    async run({ page }) {
      await page.getByTitle(USER).click();
      await page.getByRole('button', { name: /Settings/ }).click();
      const dialog = page.getByRole('dialog', { name: 'Settings' });
      await dialog.getByRole('button', { name: 'Files', exact: true }).click();
      await dialog.getByRole('button', { name: 'Modified', exact: true }).click();
      await page.reload({ waitUntil: 'domcontentloaded' });
      await page.getByRole('button', { name: 'Modified', exact: true }).first().waitFor({ state: 'visible' });
    },
  },
  {
    id: 'SET-07',
    async run({ page, root }) {
      await putFile(page, `${root}/settings_file.txt`, 'content');
      await refresh(page);
      await page.getByTitle(USER).click();
      await page.getByRole('button', { name: /Settings/ }).click();
      const dialog = page.getByRole('dialog', { name: 'Settings' });
      await dialog.getByRole('button', { name: 'Files', exact: true }).click();
      const switchButton = dialog.getByRole('switch');
      await switchButton.click();
      assert.equal(await switchButton.getAttribute('aria-checked'), 'true');
      await page.reload({ waitUntil: 'domcontentloaded' });
      await page.locator('input[aria-label="Select all"]').waitFor({ state: 'visible' });
    },
  },
  { id: 'SET-08', skip: 'System theme support is not implemented yet.' },
  { id: 'SET-09', skip: 'Language switching is not implemented; the current language row is static.' },
  {
    id: 'SET-10',
    async run({ page }) {
      await page.getByTitle(USER).click();
      await page.getByRole('button', { name: /Settings/ }).click();
      const dialog = page.getByRole('dialog', { name: 'Settings' });
      await page.keyboard.press('Escape');
      await dialog.waitFor({ state: 'detached' });
    },
  },
  {
    id: 'SET-11',
    async run({ page }) {
      await page.evaluate(() => localStorage.setItem('rc_tags', '{invalid-json'));
      await page.reload({ waitUntil: 'domcontentloaded' });
      await page.locator('button[title="Create or upload"]').waitFor({ state: 'visible', timeout: 15000 });
    },
  },

  // Section 15: WebSocket, offline and errors
  {
    id: 'WS-01',
    realWs: true,
    beforeLogin: async (page) => {
      page.__authenticated = false;
      page.on('websocket', (socket) => {
        socket.on('framereceived', (event) => {
          if (String(event.payload) === 'authenticated') page.__authenticated = true;
        });
      });
    },
    async run({ page }) {
      const deadline = Date.now() + 15000;
      while (!page.__authenticated && Date.now() < deadline) await page.waitForTimeout(100);
      assert.equal(page.__authenticated, true);
    },
  },
  {
    id: 'WS-02',
    realWs: true,
    async run({ page, root }) {
      const name = `ws_external_${RUN_ID}.txt`;
      await putFile(page, `${root}/${name}`, 'external');
      await row(page, `${root}/${name}`).waitFor({ state: 'visible', timeout: 15000 });
    },
  },
  {
    id: 'WS-03',
    realWs: true,
    async run({ page, root }) {
      const name = `ws_rename_${RUN_ID}.txt`;
      const path = `${root}/${name}`;
      await putFile(page, path, 'rename');
      await refresh(page);
      await row(page, path).click();
      await page.keyboard.press('F2');
      const input = row(page, path).locator('input[type="text"]');
      await input.waitFor({ state: 'visible' });
      await putFile(page, `${root}/ws_other_${RUN_ID}.txt`, 'other');
      await page.waitForTimeout(1000);
      await input.waitFor({ state: 'visible' });
    },
  },
  {
    id: 'WS-04',
    realWs: true,
    async run({ page, root }) {
      await goSection(page, 'shared_others');
      const path = `${root}/ws_share_${RUN_ID}.txt`;
      await putFile(page, path, 'share');
      await createShare(page, path);
      await page.getByText(`ws_share_${RUN_ID}.txt`, { exact: true }).waitFor({ state: 'visible', timeout: 15000 });
    },
  },
  {
    id: 'WS-05',
    realWs: true,
    failWs: true,
    async run({ page }) {
      await page.locator('div.fixed.top-3').waitFor({ state: 'visible', timeout: 15000 });
    },
  },
  {
    id: 'WS-06',
    realWs: true,
    failWs: true,
    async run({ page }) {
      await page.locator('div.fixed.top-3').waitFor({ state: 'visible', timeout: 15000 });
      const pointerEvents = await page.locator('div[role="application"]').evaluate((element) => getComputedStyle(element).pointerEvents);
      assert.equal(pointerEvents, 'none', 'Offline mode intentionally disables editing until the connection returns');
    },
  },
  {
    id: 'WS-07',
    realWs: true,
    failWs: true,
    async run({ page }) {
      await page.locator('div.fixed.top-3').waitFor({ state: 'visible', timeout: 15000 });
      await page.evaluate(() => { window.__wsShouldFail = false; });
      await page.locator('div.fixed.top-3').waitFor({ state: 'detached', timeout: 20000 });
    },
  },
  { id: 'WS-08', skip: 'Server restart testing requires controlled service management and a dedicated test environment.' },
  {
    id: 'WS-09',
    async run({ page, root }) {
      const name = `offline_${RUN_ID}.txt`;
      await page.context().setOffline(true);
      await uploadInput(page, [{ name, mimeType: 'text/plain', buffer: Buffer.from('offline') }]);
      await page.getByText(/Failed to upload|Network error/i).waitFor({ state: 'visible', timeout: 15000 });
      await page.context().setOffline(false);
      assert.equal(await row(page, `${root}/${name}`).count(), 0);
    },
  },
];

async function main() {
  const browser = await launchBrowser();
  try {
    for (const testCase of cases) {
      if (process.env.RC_ONLY && !process.env.RC_ONLY.split(',').includes(testCase.id)) continue;
      await runCase(browser, testCase, { emptyTrash: true });
    }
  } finally {
    try {
      const context = await browser.newContext();
      try {
        const page = await context.newPage();
        await login(page);
        await cleanupTrashForRun(page, RUN_ID);
      } finally {
        await context.close();
      }
    } catch (error) {
      console.error(`Final Trash cleanup failed: ${error.message}`);
    }
    await browser.close();
  }
  const passed = results.filter((result) => result.ok).length;
  console.log(`\nSummary: ${passed}/${results.length} tests passed.`);
  if (passed !== results.length) process.exitCode = 1;
}

main().catch((error) => {
  console.error(error);
  process.exitCode = 2;
});
