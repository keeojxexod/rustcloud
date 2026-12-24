// Additional UI/UX browser coverage. Run from web/ with:
//   RC_BASE_URL=http://127.0.0.1:8081 RC_PASS=testpass node ui-ux-e2e.mjs
// Optional: RC_SECOND_USER, RC_SECOND_PASS, RC_CHROME_PATH, RC_BROWSER_CHANNEL.
// This file intentionally does not repeat the CRUD, sharing, Trash, or version suites.

import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { chromium } from 'playwright';

const BASE_URL = (process.env.RC_BASE_URL || 'http://127.0.0.1:8081').replace(/\/$/, '');
const USER = process.env.RC_USER || 'demo';
const PASS = process.env.RC_PASS || '';
const SECOND_USER = process.env.RC_SECOND_USER || 'qweq';
const SECOND_PASS = process.env.RC_SECOND_PASS || '';
const RUN_ID = `${Date.now()}_${Math.random().toString(36).slice(2, 8)}`;
const ROOT = `ui_ux_${RUN_ID}`;
const TAG = `ui-qa-${RUN_ID}`;
const AUTH = `Basic ${Buffer.from(`${USER}:${PASS}`, 'utf8').toString('base64')}`;
const results = [];
const avatarPng = await readFile(new URL('./src/assets/hero.png', import.meta.url));

if (!PASS) {
  console.error('Set RC_PASS before running this suite.');
  process.exit(2);
}

function record(id, ok, detail = '') {
  results.push({ id, ok, detail });
  console.log(`${ok ? 'PASS' : 'FAIL'}: ${id}${detail ? ` — ${detail}` : ''}`);
}

function encodePath(path) {
  return path.split('/').map(encodeURIComponent).join('/');
}

function davUrl(path, user = USER) {
  return `${BASE_URL}/remote.php/dav/files/${encodeURIComponent(user)}/${encodePath(path)}`;
}

async function api(page, method, path, options = {}) {
  return page.request.fetch(path, {
    ...options,
    method,
    headers: {
      Authorization: AUTH,
      ...(options.headers || {}),
    },
    timeout: 60000,
  });
}

async function putFile(page, path, content = 'ui qa') {
  const response = await api(page, 'PUT', davUrl(path), {
    data: content,
    headers: { 'Content-Type': 'text/plain' },
  });
  assert.ok([201, 204].includes(response.status()), `PUT ${path}: ${response.status()}`);
}

async function setFavorite(page, path) {
  const response = await api(page, 'PROPPATCH', davUrl(path), {
    headers: { 'Content-Type': 'application/xml' },
    data: '<?xml version="1.0"?><d:propertyupdate xmlns:d="DAV:" xmlns:oc="http://owncloud.org/ns"><d:set><d:prop><oc:favorite>1</oc:favorite></d:prop></d:set></d:propertyupdate>',
  });
  assert.equal(response.status(), 207, `Could not favorite ${path}`);
}

async function createShare(page, path, shareType, permissions = 31) {
  const body = new URLSearchParams({ path: `/${path}`, shareType: String(shareType), permissions: String(permissions) });
  if (shareType === 0) body.set('shareWith', SECOND_USER);
  const response = await api(page, 'POST', `${BASE_URL}/ocs/v2.php/apps/files_sharing/api/v1/shares?format=json`, {
    data: body.toString(),
    headers: { 'Content-Type': 'application/x-www-form-urlencoded', 'OCS-APIRequest': 'true' },
  });
  assert.equal(response.status(), 200, `Could not create share for ${path}: ${response.status()}`);
}

async function setupFixture(page) {
  assert.equal((await api(page, 'MKCOL', davUrl(ROOT))).status(), 201, 'Could not create fixture root');
  await putFile(page, `${ROOT}/notes.txt`, 'notes');
  await putFile(page, `${ROOT}/favorite.txt`, 'favorite');
  await putFile(page, `${ROOT}/long file name with spaces and a very long suffix _abcdefghijklmnopqrstuvwxyz.txt`, 'long');
  await putFile(page, `${ROOT}/delete-me.txt`, 'delete me');
  const image = await api(page, 'PUT', davUrl(`${ROOT}/image.png`), {
    data: avatarPng,
    headers: { 'Content-Type': 'image/png' },
  });
  assert.ok([201, 204].includes(image.status()), `Could not put fixture image: ${image.status()}`);
  await setFavorite(page, ROOT);
  await setFavorite(page, `${ROOT}/favorite.txt`);
  const tag = await api(page, 'POST', `${BASE_URL}/api/tags`, {
    data: JSON.stringify({ path: `${ROOT}/favorite.txt`, tag: TAG }),
    headers: { 'Content-Type': 'application/json' },
  });
  assert.equal(tag.status(), 200, 'Could not create fixture tag');
  await createShare(page, `${ROOT}/favorite.txt`, 3);
  if (SECOND_PASS) {
    try {
      await createShare(page, `${ROOT}/favorite.txt`, 0, 1);
    } catch (error) {
      console.warn(`Optional recipient share was not created: ${error.message}`);
    }
  }
  assert.equal((await api(page, 'DELETE', davUrl(`${ROOT}/delete-me.txt`))).status(), 204);
}

async function cleanupFixture(page) {
  try {
    const response = await api(page, 'GET', `${BASE_URL}/ocs/v2.php/apps/files_sharing/api/v1/shares?format=json`, {
      headers: { 'OCS-APIRequest': 'true' },
    });
    if (response.ok()) {
      const payload = await response.json();
      for (const share of payload?.ocs?.data || []) {
        if (!String(share.path || '').includes(ROOT)) continue;
        await api(page, 'DELETE', `${BASE_URL}/ocs/v2.php/apps/files_sharing/api/v1/shares/${share.id}?format=json`, {
          headers: { 'OCS-APIRequest': 'true' },
        });
      }
    }
  } catch (error) {
    console.error(`Fixture share cleanup: ${error.message}`);
  }
  try {
    await api(page, 'DELETE', davUrl(ROOT));
  } catch (error) {
    console.error(`Fixture root cleanup: ${error.message}`);
  }
  // Remove only this run's Trash entries; never empty another user's/test's Trash.
  try {
    const response = await api(page, 'PROPFIND', `${BASE_URL}/remote.php/dav/trashbin/${encodeURIComponent(USER)}/trash/`, {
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
      await api(page, 'DELETE', trashUrl);
    }
  } catch (error) {
    console.error(`Fixture Trash cleanup: ${error.message}`);
  }
}

async function launchBrowser() {
  const options = { headless: true };
  if (process.env.RC_CHROME_PATH) return chromium.launch({ ...options, executablePath: process.env.RC_CHROME_PATH });
  if (process.env.RC_BROWSER_CHANNEL) return chromium.launch({ ...options, channel: process.env.RC_BROWSER_CHANNEL });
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

async function login(page, user = USER, pass = PASS) {
  await page.goto(BASE_URL, { waitUntil: 'domcontentloaded', timeout: 60000 });
  await page.locator('#login-user').fill(user);
  await page.locator('#login-pass').fill(pass);
  await page.getByRole('button', { name: 'Sign in' }).click();
  await page.locator('[data-testid="new-button"]').waitFor({ timeout: 30000 });
}

async function goFiles(page, path = '') {
  await page.evaluate((value) => { window.location.hash = `#/files${value ? `/${value.split('/').map(encodeURIComponent).join('/')}` : ''}`; }, path);
  await page.locator('[data-testid="new-button"]').waitFor({ timeout: 30000 });
}

async function openSettings(page, user = USER) {
  await page.locator(`button[aria-label="${user}"]`).click();
  await page.getByRole('button', { name: 'Settings', exact: true }).click();
  await page.getByRole('dialog', { name: 'Settings' }).waitFor({ timeout: 10000 });
}

async function noHorizontalOverflow(page) {
  const dimensions = await page.evaluate(() => ({ scroll: document.documentElement.scrollWidth, viewport: innerWidth }));
  assert.ok(dimensions.scroll <= dimensions.viewport + 1, `Horizontal overflow: ${dimensions.scroll} > ${dimensions.viewport}`);
}

async function runCase(browser, test) {
  const context = await browser.newContext({ viewport: test.viewport || { width: 1440, height: 900 }, acceptDownloads: true });
  const page = await context.newPage();
  const pageErrors = [];
  const consoleErrors = [];
  const httpErrors = [];
  page.on('pageerror', error => pageErrors.push(error.message));
  page.on('console', message => { if (message.type() === 'error') consoleErrors.push(message.text()); });
  page.on('response', response => { if (response.status() >= 400) httpErrors.push(`${response.status()} ${response.url()}`); });
  try {
    await test.run({ page, context, root: ROOT, tag: TAG, consoleErrors, httpErrors });
    assert.deepEqual(pageErrors, [], `Browser page errors: ${pageErrors.join('; ')}`);
    record(test.id, true);
  } catch (error) {
    record(test.id, false, error.message.split('\n')[0]);
  } finally {
    await context.close();
  }
}

const cases = [
  {
    id: 'AUTH-UI-02 wrong password is recoverable',
    async run({ page }) {
      await page.goto(BASE_URL, { waitUntil: 'domcontentloaded' });
      await page.locator('#login-user').fill(USER);
      await page.locator('#login-pass').fill('definitely-wrong');
      await page.getByRole('button', { name: 'Sign in' }).click();
      await page.getByText('Invalid username or password', { exact: true }).waitFor({ timeout: 15000 });
      assert.equal(await page.getByRole('button', { name: 'Sign in' }).isEnabled(), true);
      assert.equal(await page.evaluate(() => localStorage.getItem('rc_auth')), null);
    },
  },
  {
    id: 'AUTH-UI-06 logout clears session',
    async run({ page }) {
      await login(page);
      await page.locator(`button[aria-label="${USER}"]`).click();
      await page.getByRole('button', { name: 'Sign out', exact: true }).click();
      await page.locator('#login-user').waitFor({ timeout: 10000 });
      assert.equal(await page.evaluate(() => localStorage.getItem('rc_auth')), null);
      assert.equal(await page.evaluate(() => localStorage.getItem('rc_user')), null);
    },
  },
  {
    id: 'NAV-UI-01 home and deep link',
    async run({ page, root }) {
      await login(page);
      await goFiles(page, root);
      await page.locator(`[data-path="${root}/notes.txt"]`).waitFor({ timeout: 15000 });
      await page.locator('button').filter({ hasText: 'Rustcloud' }).first().click();
      await page.locator(`[data-path="${root}"]`).waitFor({ timeout: 15000 });
      await page.goto(`${BASE_URL}/#/files/${encodePath(root)}`, { waitUntil: 'domcontentloaded' });
      await page.locator(`[data-path="${root}/notes.txt"]`).waitFor({ timeout: 15000 });
      await page.getByRole('banner').getByRole('button', { name: 'All files', exact: true }).first().click();
      await page.locator(`[data-path="${root}"]`).waitFor({ timeout: 15000 });
    },
  },
  {
    id: 'PAGES-UI-01 every section renders loaded content',
    async run({ page, root, tag }) {
      await login(page);
      const routes = [
        ['recent', 'notes.txt'],
        ['favorites', root],
        ['tags', `#${tag}`],
        ['shares', 'favorite.txt'],
        ['shared_others', 'favorite.txt'],
        ['shared_me', 'Nothing shared with you'],
        ['activity', 'You created file'],
        ['search?q=notes', 'notes.txt'],
      ];
      const main = page.locator('main');
      for (const [route, expected] of routes) {
        await page.evaluate(value => { window.location.hash = `#/${value}`; }, route);
        const expectedLocator = route === 'shared_me'
          ? main.getByText(expected, { exact: false }).first().or(main.locator('[data-path]').first())
          : main.getByText(expected, { exact: false }).first();
        await expectedLocator.waitFor({ timeout: 20000 });
        await main.getByText('Loading...', { exact: true }).waitFor({ state: 'detached', timeout: 20000 }).catch(() => {});
      }
    },
  },
  {
    id: 'LIST-UI-01 grid hover preserves geometry and full name',
    async run({ page, root }) {
      await login(page);
      await goFiles(page, root);
      await page.getByRole('button', { name: 'Grid view', exact: true }).click();
      const longName = 'long file name with spaces and a very long suffix _abcdefghijklmnopqrstuvwxyz.txt';
      const card = page.locator(`[data-path="${root}/${longName}"]`);
      await card.waitFor({ timeout: 15000 });
      const name = card.locator('span[data-tooltip], span[title]').first();
      const fullName = await name.getAttribute('data-tooltip') || await name.getAttribute('title');
      assert.equal(fullName, longName);
      await name.evaluate(element => element.setAttribute('data-tooltip-delay', '50'));
      const before = await card.boundingBox();
      await name.hover();
      await page.getByRole('tooltip').waitFor({ timeout: 5000 });
      assert.equal(await page.getByRole('tooltip').innerText(), longName);
      const after = await card.boundingBox();
      assert.deepEqual(after, before, 'Hover changed the card geometry');
      await noHorizontalOverflow(page);
    },
  },
  {
    id: 'LIST-UI-02 sort header changes field and direction',
    async run({ page, root }) {
      await login(page);
      await goFiles(page, root);
      const modified = page.locator('main').getByRole('button', { name: 'Modified', exact: true }).first();
      await modified.click();
      await page.waitForFunction(() => location.hash.includes('sort=date') && location.hash.includes('dir=desc'));
      await modified.click();
      await page.waitForFunction(() => location.hash.includes('sort=date') && location.hash.includes('dir=asc'));
    },
  },
  {
    id: 'SEL-UI-01 shift range and Escape clear checks',
    async run({ page, root }) {
      await login(page);
      await goFiles(page, root);
      const rows = page.locator('[data-path]');
      await rows.nth(0).click();
      await rows.nth(2).click({ modifiers: ['Shift'] });
      assert.ok(await page.locator('input[type="checkbox"]:checked').count() >= 2);
      await page.locator('[data-testid="selection-panel"]').waitFor();
      await page.keyboard.press('Escape');
      assert.equal(await page.locator('input[type="checkbox"]:checked').count(), 0);
    },
  },
  {
    id: 'SEL-UI-02 mouse marquee selects without activating controls',
    async run({ page, root }) {
      await login(page);
      await goFiles(page, root);
      const main = await page.locator('main').boundingBox();
      assert.ok(main);
      await page.mouse.move(main.x + 30, main.y + main.height - 30);
      await page.mouse.down();
      await page.mouse.move(main.x + 30, main.y + 100, { steps: 15 });
      await page.mouse.up();
      await page.locator('[data-testid="selection-panel"]').waitFor({ timeout: 5000 });
      assert.ok(await page.locator('input[type="checkbox"]:checked').count() > 0);
      await page.keyboard.press('Escape');
      assert.equal(await page.locator('input[type="checkbox"]:checked').count(), 0);
    },
  },
  {
    id: 'SEARCH-UI-01 dialog results support hover and keyboard',
    async run({ page }) {
      await login(page);
      await page.locator('button[aria-label="Search"]').first().click();
      const dialog = page.getByRole('dialog', { name: 'Search' });
      await dialog.waitFor();
      await dialog.locator('input').fill('notes');
      await dialog.locator('[data-search-index]').first().waitFor({ timeout: 15000 });
      await dialog.locator('[data-search-index]').first().hover();
      await dialog.locator('input').press('ArrowDown');
      assert.ok(await dialog.locator('[data-search-index]').count() > 0);
      await page.keyboard.press('Escape');
      assert.equal(await page.getByRole('dialog', { name: 'Search' }).count(), 0);
    },
  },
  {
    id: 'SEARCH-UI-02 Ctrl+K opens search dialog',
    async run({ page }) {
      await login(page);
      await page.keyboard.press('Control+k');
      await page.getByRole('dialog', { name: 'Search' }).waitFor({ timeout: 5000 });
    },
  },
  {
    id: 'SETTINGS-UI-01 tabs, theme, accent and file preferences',
    async run({ page }) {
      await login(page);
      await openSettings(page);
      const dialog = page.getByRole('dialog', { name: 'Settings' });
      for (const [tab, heading] of [['General', 'General'], ['Appearance', 'Interface and theme'], ['Files', 'Files'], ['About', 'About Rustcloud']]) {
        await dialog.getByRole('button', { name: tab, exact: true }).click();
        await dialog.getByRole('heading', { name: heading, exact: true }).waitFor();
      }
      await dialog.getByRole('button', { name: 'Appearance', exact: true }).click();
      await dialog.getByRole('button', { name: 'Dark', exact: true }).click();
      assert.equal(await page.evaluate(() => document.documentElement.getAttribute('data-theme')), 'dark');
      await dialog.getByRole('button', { name: 'Light', exact: true }).click();
      await dialog.getByRole('button', { name: 'Sky Cyan', exact: true }).click();
      assert.equal(await page.evaluate(() => document.documentElement.getAttribute('data-accent')), 'sky');
      await dialog.getByRole('button', { name: 'Files', exact: true }).click();
      await dialog.getByRole('button', { name: 'Grid', exact: true }).click();
      assert.equal(await page.evaluate(() => localStorage.getItem('rc_view_mode')), 'grid');
      const switchButton = dialog.getByRole('switch', { name: 'Always show checkboxes' });
      await switchButton.click();
      assert.equal(await switchButton.getAttribute('aria-checked'), 'true');
      await switchButton.click();
      await page.keyboard.press('Escape');
      assert.equal(await page.getByRole('dialog', { name: 'Settings' }).count(), 0);
    },
  },
  {
    id: 'SETTINGS-UI-02 avatar upload and reset',
    async run({ page }) {
      await login(page);
      await api(page, 'DELETE', `${BASE_URL}/index.php/avatar/`);
      const squareAvatar = await page.request.get(`${BASE_URL}/remote.php/dav/avatars/${USER}/512.png`, { headers: { Authorization: AUTH } });
      assert.equal(squareAvatar.status(), 200);
      const squareAvatarBytes = await squareAvatar.body();
      await openSettings(page);
      const dialog = page.getByRole('dialog', { name: 'Settings' });
      await dialog.getByRole('button', { name: 'General', exact: true }).click();
      const uploaded = page.waitForResponse(response => response.url().includes('/index.php/avatar/') && response.request().method() === 'POST');
      await dialog.locator('input[type="file"]').setInputFiles({ name: 'avatar.png', mimeType: 'image/png', buffer: squareAvatarBytes });
      assert.equal((await uploaded).status(), 200);
      let avatar = await page.request.get(`${BASE_URL}/remote.php/dav/avatars/${USER}/64.png`, { headers: { Authorization: AUTH } });
      assert.equal(avatar.headers()['x-nc-is-custom-avatar'], '1');
      const removed = page.waitForResponse(response => response.url().includes('/index.php/avatar/') && response.request().method() === 'DELETE');
      await dialog.getByRole('button', { name: 'Reset', exact: true }).click();
      assert.equal((await removed).status(), 200);
      avatar = await page.request.get(`${BASE_URL}/remote.php/dav/avatars/${USER}/64.png`, { headers: { Authorization: AUTH } });
      assert.equal(avatar.headers()['x-nc-is-custom-avatar'], '0');
      await page.keyboard.press('Escape');
    },
  },
  {
    id: 'LIGHTBOX-UI-01 previous wraps and close button works',
    async run({ page, root }) {
      await login(page);
      await goFiles(page, root);
      const firstPath = await page.locator('[data-path]').first().getAttribute('data-path');
      await page.locator(`[data-path="${firstPath}"]`).dblclick();
      const dialog = page.getByRole('dialog');
      await dialog.waitFor({ timeout: 10000 });
      const initial = await dialog.innerText();
      const total = initial.match(/(\d+)\s*\/\s*(\d+)/)?.[2];
      assert.ok(total, `Missing Lightbox counter: ${initial}`);
      assert.ok(initial.includes(`1 / ${total}`), `Expected first Lightbox item, got: ${initial}`);
      await page.keyboard.press('ArrowLeft');
      await page.waitForFunction(value => document.querySelector('[role="dialog"]')?.innerText.includes(value), `${total} / ${total}`);
      await dialog.getByRole('button', { name: 'Close (Esc)', exact: true }).click();
      assert.equal(await page.getByRole('dialog').count(), 0);
    },
  },
  {
    id: 'A11Y-UI-01 dialogs have accessible names',
    async run({ page, root }) {
      await login(page);
      await page.locator('button[aria-label="Search"]').first().click();
      assert.equal(await page.getByRole('dialog', { name: 'Search' }).count(), 1);
      await page.keyboard.press('Escape');
      await openSettings(page);
      assert.equal(await page.getByRole('dialog', { name: 'Settings' }).count(), 1);
      await page.keyboard.press('Escape');
      await goFiles(page, root);
      await page.locator(`[data-path="${root}/image.png"]`).dblclick();
      const dialog = page.getByRole('dialog');
      await dialog.waitFor();
      const label = await dialog.evaluate(element => element.getAttribute('aria-label') || element.getAttribute('aria-labelledby'));
      assert.ok(label, 'Lightbox dialog has no accessible name');
    },
  },
  {
    id: 'RESP-UI-01 mobile drawer, search, settings and overflow',
    viewport: { width: 390, height: 844 },
    async run({ page }) {
      await login(page);
      await noHorizontalOverflow(page);
      await page.getByRole('button', { name: 'Open menu', exact: true }).click();
      await page.getByRole('button', { name: 'Close menu' }).waitFor();
      await page.getByRole('button', { name: 'Recent', exact: true }).click();
      await page.waitForFunction(() => location.hash.startsWith('#/recent'));
      await page.waitForFunction(() => {
        const button = [...document.querySelectorAll('button')].find(element =>
          ['aria-label', 'title', 'data-tooltip'].some(attribute => element.getAttribute(attribute) === 'Close menu'),
        );
        return button && button.getBoundingClientRect().right <= 0;
      });
      await page.getByRole('banner').getByLabel('Search').click();
      const search = page.getByRole('dialog', { name: 'Search' });
      await search.waitFor();
      await search.locator('input').fill('notes');
      await search.locator('[data-search-index]').first().waitFor({ timeout: 15000 });
      await page.keyboard.press('Escape');
      await page.getByRole('button', { name: 'Open menu', exact: true }).click();
      await openSettings(page);
      await page.getByRole('dialog', { name: 'Settings' }).getByRole('button', { name: 'Appearance', exact: true }).click();
      await page.keyboard.press('Escape');
      await noHorizontalOverflow(page);
    },
  },
  {
    id: 'RESP-UI-02 mobile Lightbox is not covered by Inspector',
    viewport: { width: 390, height: 844 },
    async run({ page, root }) {
      await login(page);
      await goFiles(page, root);
      await page.locator(`[data-path="${root}/image.png"]`).dblclick();
      await page.getByRole('dialog').waitFor({ timeout: 10000 });
      const geometry = await page.evaluate(() => {
        const image = document.querySelector('[role="dialog"] img');
        const inspector = document.querySelector('aside.rc-inspector');
        const imageRect = image?.getBoundingClientRect();
        const inspectorRect = inspector?.getBoundingClientRect();
        if (!imageRect || !inspectorRect) return { overlap: 0, inspectorVisible: false };
        const width = Math.max(0, Math.min(imageRect.right, inspectorRect.right) - Math.max(imageRect.left, inspectorRect.left));
        const height = Math.max(0, Math.min(imageRect.bottom, inspectorRect.bottom) - Math.max(imageRect.top, inspectorRect.top));
        return { overlap: width * height, inspectorVisible: !!inspector && getComputedStyle(inspector).display !== 'none' };
      });
      assert.equal(geometry.inspectorVisible, false, 'Inspector remains visible over mobile Lightbox');
      assert.equal(geometry.overlap, 0, 'Inspector intersects the preview image');
    },
  },
  {
    id: 'TOAST-UI-01 Undo restores deleted row and server file',
    async run({ page, root }) {
      await login(page);
      const path = `${root}/undo-${RUN_ID}.txt`;
      await putFile(page, path, 'undo content');
      await goFiles(page, root);
      await page.locator(`[data-path="${path}"]`).waitFor({ timeout: 15000 });
      await page.locator(`[data-path="${path}"]`).click({ button: 'right' });
      await page.getByRole('button', { name: 'Delete', exact: true }).click();
      await page.getByRole('button', { name: 'Undo', exact: true }).waitFor({ timeout: 10000 });
      await page.getByRole('button', { name: 'Undo', exact: true }).click();
      await page.locator(`[data-path="${path}"]`).waitFor({ timeout: 10000 });
      const response = await api(page, 'GET', davUrl(path));
      assert.equal(response.status(), 200);
      await api(page, 'DELETE', davUrl(path));
    },
  },
  {
    id: 'CONSOLE-UI-01 all routes are free of browser errors',
    async run({ page, context, consoleErrors, httpErrors }) {
      const cdp = await context.newCDPSession(page);
      await cdp.send('Network.clearBrowserCache');
      await login(page);
      for (const route of ['files', 'recent', 'favorites', 'tags', 'shares', 'shared_others', 'shared_me', 'activity', 'trash', 'search?q=notes']) {
        await page.evaluate(value => { window.location.hash = `#/${value}`; }, route);
        await page.waitForTimeout(350);
      }
      await page.waitForLoadState('networkidle', { timeout: 10000 }).catch(() => {});
      await page.waitForTimeout(500);
      assert.deepEqual(httpErrors, [], `HTTP errors: ${httpErrors.join('; ')}`);
      assert.deepEqual(consoleErrors, [], `Console errors: ${consoleErrors.join('; ')}`);
    },
  },
];

async function main() {
  const browser = await launchBrowser();
  const fixtureContext = await browser.newContext();
  const fixturePage = await fixtureContext.newPage();
  try {
    await setupFixture(fixturePage);
    const only = process.env.RC_ONLY || '';
    for (const test of cases) {
      if (!only || test.id.includes(only)) await runCase(browser, test);
    }
  } finally {
    await cleanupFixture(fixturePage).catch(error => console.error(error.message));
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
