import assert from 'node:assert/strict';
import { chromium } from 'playwright';

const base = (process.env.RC_BASE_URL || 'http://127.0.0.1:8080').replace(/\/$/, '');
const user = process.env.RC_USER || 'demo';
const pass = process.env.RC_PASS;
if (!pass) {
  console.error('Set RC_PASS before running this suite.');
  process.exit(2);
}
const auth = `Basic ${Buffer.from(`${user}:${pass}`, 'utf8').toString('base64')}`;
const folder = `PanelTest-${Date.now()}`;
const filePath = `${folder}/note.txt`;
const encodePath = (path) => path.split('/').map(encodeURIComponent).join('/');
const davPath = (path) => `/remote.php/dav/files/${encodeURIComponent(user)}/${encodePath(path)}`;
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

async function request(path, options = {}) {
  const response = await fetch(base + path, {
    ...options,
    headers: { Authorization: auth, ...(options.headers || {}) },
  });
  return response;
}

async function put(path, body, mtime) {
  const response = await request(davPath(path), {
    method: 'PUT',
    body,
    headers: mtime ? { 'X-OC-MTime': String(mtime) } : {},
  });
  assert.ok([201, 204].includes(response.status), `PUT ${path}: ${response.status}`);
}

async function fileId(path) {
  const response = await request(davPath(path), {
    method: 'PROPFIND',
    headers: { Depth: '0' },
  });
  assert.equal(response.status, 207);
  const xml = await response.text();
  const id = xml.match(/<oc:fileid>(\d+)<\/oc:fileid>/)?.[1];
  assert.ok(id, 'fileId missing');
  return id;
}

async function versionContent(id, timestamp) {
  const response = await request(`/remote.php/dav/versions/${encodeURIComponent(user)}/versions/${id}/${timestamp}`);
  assert.equal(response.status, 200);
  return response.text();
}

async function currentContent(path) {
  const response = await request(davPath(path));
  assert.equal(response.status, 200);
  return response.text();
}

async function main() {
  const mkdir = await request(davPath(folder), { method: 'MKCOL' });
  assert.equal(mkdir.status, 201);
  const start = Math.floor(Date.now() / 1000) - 20;
  for (let i = 0; i < 12; i += 1) {
    await put(filePath, `version ${i + 1}`, start + i);
  }
  const id = await fileId(filePath);
  const browser = await chromium.launch({
    headless: true,
    ...(process.env.RC_CHROME_PATH
      ? { executablePath: process.env.RC_CHROME_PATH }
      : { channel: 'msedge' }),
  });
  const page = await browser.newPage({ viewport: { width: 1440, height: 500 } });
  const errors = [];
  const activityRequests = [];
  page.on('pageerror', (error) => errors.push(error.message));
  page.on('request', (request) => {
    if (request.url().includes('/activity') && request.url().includes(`object_id=${id}`)) {
      activityRequests.push(request.url());
    }
  });

  try {
    await page.goto(base, { waitUntil: 'networkidle' });
    await page.fill('input[type="text"]', user);
    await page.fill('input[type="password"]', pass);
    await page.click('button[type="submit"]');
    await page.waitForSelector(`[data-path="${folder}"]`);

    const folderIconWidth = await page.locator(`[data-path="${folder}"] svg`).first().getAttribute('width');
    assert.equal(folderIconWidth, '19', 'folder icons are 4px larger');
    const sizeHeader = page.getByTestId('size-header');
    const sizeHeaderButton = sizeHeader.getByRole('button');
    const sizeHeaderBox = await sizeHeader.boundingBox();
    const sizeHeaderButtonBox = await sizeHeaderButton.boundingBox();
    assert.ok(Math.abs(sizeHeaderBox.x + sizeHeaderBox.width - sizeHeaderButtonBox.x - sizeHeaderButtonBox.width) < 1, 'Size header is right aligned');
    const modifiedHeader = page.getByTestId('header-modified');
    const modifiedSortIndicator = page.getByTestId('sort-indicator-modified');
    const modifiedLabel = modifiedHeader.locator('span').first();
    const modifiedLabelBefore = await modifiedLabel.boundingBox();
    assert.equal(await modifiedSortIndicator.evaluate((element) => getComputedStyle(element).opacity), '0', 'sort indicator is transparent at rest without leaving layout space');
    await modifiedHeader.hover();
    await page.waitForTimeout(60);
    assert.equal(await modifiedSortIndicator.evaluate((element) => getComputedStyle(element).opacity), '1', 'sort indicator is visible on its column hover');
    const modifiedLabelAfter = await modifiedLabel.boundingBox();
    assert.ok(Math.abs(modifiedLabelBefore.x - modifiedLabelAfter.x) < 0.1, 'sort indicator does not move the column title');
    await page.mouse.move(20, 20);
    await page.waitForTimeout(60);
    assert.equal(await modifiedSortIndicator.evaluate((element) => getComputedStyle(element).opacity), '0', 'sort indicator disappears after leaving the column');

    await page.locator(`[data-path="${folder}"]`).dblclick();
    await page.waitForSelector(`[data-path="${filePath}"]`);
    const fileSize = page.locator(`[data-path="${filePath}"]`).getByTestId('file-size');
    const fileSizeFont = await fileSize.evaluate((element) => getComputedStyle(element).fontFamily);
    assert.match(fileSizeFont, /mono/i, 'file size uses a monospace font');
    assert.equal(await fileSize.locator('span').last().evaluate((element) => getComputedStyle(element).fontFamily), fileSizeFont, 'size unit uses the same monospace font');
    await page.locator(`[data-path="${filePath}"]`).dblclick();
    await page.waitForSelector('[data-testid="file-versions"]');
    await page.waitForSelector('[data-testid="file-activity"]');
    await page.waitForTimeout(500);

    const viewerDownload = page.locator('.rc-preview-download');
    await viewerDownload.hover();
    await page.waitForTimeout(200);
    const viewerDownloadShadow = await viewerDownload.evaluate((element) => getComputedStyle(element).boxShadow);
    assert.notEqual(viewerDownloadShadow, 'none', 'viewer Download has a surrounding hover shadow');
    assert.ok(viewerDownloadShadow.includes('14px'), 'viewer Download shadow has a full outer glow');
    const viewerDownloadBox = await viewerDownload.boundingBox();
    await page.mouse.move(viewerDownloadBox.x + viewerDownloadBox.width / 2, viewerDownloadBox.y + viewerDownloadBox.height / 2);
    await page.mouse.down();
    await page.waitForTimeout(200);
    const viewerDownloadScale = await viewerDownload.evaluate((element) => getComputedStyle(element).scale);
    assert.ok(Math.abs(Number.parseFloat(viewerDownloadScale) - 0.98) < 0.001, 'viewer Download has shared press feedback');
    await page.mouse.move(20, 20);
    await page.mouse.up();
    const linkDragPrevented = await viewerDownload.evaluate((element) => {
      const event = new DragEvent('dragstart', { bubbles: true, cancelable: true });
      element.dispatchEvent(event);
      return event.defaultPrevented;
    });
    assert.ok(linkDragPrevented, 'links cannot start native drag behavior');

    const moveButton = page.locator('aside.rc-inspector').last().getByTestId('inspector-add-to-buffer');
    await moveButton.scrollIntoViewIfNeeded();
    const moveBox = await moveButton.boundingBox();
    await page.mouse.move(moveBox.x + moveBox.width / 2, moveBox.y + moveBox.height / 2);
    await page.mouse.down();
    await page.waitForTimeout(200);
    const moveScale = await moveButton.evaluate((element) => getComputedStyle(element).scale);
    assert.ok(Math.abs(Number.parseFloat(moveScale) - 0.98) < 0.001, 'Move uses the shared press feedback');
    await page.mouse.move(20, 20);
    await page.mouse.up();

    const versions = page.locator('[data-version-current]');
    const activity = page.getByTestId('activity-row');
    assert.equal(await versions.count(), 10, 'versions initially show 10');
    assert.equal(await page.getByTestId('file-versions').locator('button[aria-label="Version actions"]').count(), 0, 'version ... button is removed');
    assert.equal(await versions.first().getAttribute('role'), 'button', 'whole version row is clickable');
    assert.equal(await activity.count(), 10, 'activity initially shows 10');
    assert.ok(activityRequests.some((url) => url.includes('limit=50')), 'activity requests limit=50');

    const download = page.getByTestId('inspector-download');
    const downloadHeight = await download.evaluate((element) => element.getBoundingClientRect().height);
    assert.ok(downloadHeight >= 30, `Download keeps its height (${downloadHeight}px)`);
    const inspectorScroll = page.locator('aside.rc-inspector div.overflow-y-auto').first();
    const inspectorScrollbar = page.locator('aside.rc-inspector + .rc-auto-scrollbar');
    assert.equal(await inspectorScrollbar.evaluate((element) => getComputedStyle(element).opacity), '0', 'inspector scrollbar is hidden at rest');
    await inspectorScroll.evaluate((element) => {
      element.scrollTop += 40;
      element.dispatchEvent(new Event('scroll'));
    });
    await page.waitForTimeout(200);
    assert.equal(await inspectorScrollbar.evaluate((element) => getComputedStyle(element).opacity), '1', 'inspector scrollbar appears while scrolling');
    await page.waitForTimeout(1000);
    assert.equal(await inspectorScrollbar.evaluate((element) => getComputedStyle(element).opacity), '0', 'inspector scrollbar hides after scrolling');

    const activityDays = page.getByTestId('activity-day');
    assert.ok(await activityDays.count() >= 1, 'activity is grouped by day');
    const activityHeaderBox = await page.getByTestId('file-activity').locator('span').first().boundingBox();
    const activityDateBox = await page.getByTestId('activity-day').first().locator('div').first().boundingBox();
    const versionsHeaderBox = await page.getByTestId('file-versions').locator('div').first().boundingBox();
    const firstVersionTextBox = await versions.first().locator('span').first().boundingBox();
    const activityTextGap = activityDateBox.y - activityHeaderBox.y - activityHeaderBox.height;
    const versionsTextGap = firstVersionTextBox.y - versionsHeaderBox.y - versionsHeaderBox.height;
    assert.ok(Math.abs(activityTextGap - versionsTextGap) < 1, `Activity and Versions visible header spacing matches (${activityTextGap}px vs ${versionsTextGap}px)`);
    const firstActivityText = await activity.first().innerText();
    assert.match(firstActivityText, /\d{2}:\d{2}/, 'activity row includes time');
    assert.ok(!firstActivityText.includes('You '), 'activity row does not use textual You');
    assert.equal(await activity.first().getByTestId('activity-text').evaluate((element) => getComputedStyle(element).whiteSpace), 'normal', 'activity text wraps');
    assert.equal(await activity.first().evaluate((element) => getComputedStyle(element).userSelect), 'text', 'activity text is selectable');
    assert.equal(await activity.first().locator('time').evaluate((element) => element.nextElementSibling?.getAttribute('data-testid')), 'activity-user', 'time precedes user avatar');
    const activityAvatarGap = await activity.first().evaluate((element) => {
      const time = element.querySelector('time').getBoundingClientRect();
      const avatar = element.querySelector('[data-testid="activity-user"]').getBoundingClientRect();
      return avatar.left - time.right;
    });
    assert.ok(activityAvatarGap <= 6, 'activity avatar sits close to the time');
    const activityUser = activity.first().getByTestId('activity-user');
    const activityUserTooltip = await activityUser.getAttribute('data-tooltip');
    assert.ok(activityUserTooltip && activityUserTooltip.length > 0, 'activity avatar has full username tooltip');
    await activityUser.evaluate((element) => element.setAttribute('data-tooltip-delay', '50'));
    await activityUser.hover();
    await page.getByRole('tooltip').waitFor();
    assert.equal(await page.getByRole('tooltip').innerText(), activityUserTooltip, 'username tooltip is visible');
    await page.mouse.move(20, 20);

    assert.equal(await page.getByTestId('file-versions').getByText('Current', { exact: true }).count(), 0, 'Current badge is hidden');
    const versionIconLeft = await versions.first().locator('svg').first().evaluate((element) => element.getBoundingClientRect().left);
    const activityIconLeft = await page.getByTestId('file-activity').locator('span').first().locator('svg').evaluate((element) => element.getBoundingClientRect().left);
    assert.ok(Math.abs(versionIconLeft - activityIconLeft) < 1, 'version icons align with panel content');

    await page.mouse.move(20, 20);
    const versionRow = versions.first();
    const versionSize = versionRow.locator('span').last();
    const versionRowBox = await versionRow.boundingBox();
    const versionSizeBox = await versionSize.boundingBox();
    const versionsSectionBox = await page.getByTestId('file-versions').boundingBox();
    const versionIconBox = await versionRow.locator('svg').first().boundingBox();
    assert.ok(Math.abs(versionsSectionBox.x + versionsSectionBox.width - versionSizeBox.x - versionSizeBox.width) < 1, 'version size is aligned to the panel right edge');
    assert.ok(versionRowBox.x < versionIconBox.x && versionRowBox.x + versionRowBox.width > versionSizeBox.x + versionSizeBox.width, 'version hover background extends beyond the content');
    assert.match(await versionSize.evaluate((element) => getComputedStyle(element).fontFamily), /mono/i, 'version size uses monospace');
    assert.equal(await versionRow.getAttribute('data-tooltip'), 'off', 'version row tooltip is disabled');
    await versionRow.evaluate((element) => element.setAttribute('data-tooltip-delay', '50'));
    const versionBackground = await versionRow.evaluate((element) => getComputedStyle(element).backgroundColor);
    await versionRow.hover();
    await page.waitForTimeout(100);
    const versionHoverBackground = await versionRow.evaluate((element) => getComputedStyle(element).backgroundColor);
    assert.notEqual(versionHoverBackground, versionBackground, 'version row highlights on hover like menu items');
    assert.equal(await page.getByRole('tooltip').count(), 0, 'version row does not show a tooltip');
    await page.mouse.move(20, 20);

    await page.getByTestId('versions-show-all').click();
    assert.equal(await versions.count(), 12, 'Show all expands versions');
    await page.getByTestId('versions-show-all').click();
    assert.equal(await versions.count(), 10, 'Show less collapses versions');
    await page.getByTestId('activity-show-all').click();
    assert.equal(await activity.count(), 12, 'Show all expands activity');
    await page.getByTestId('activity-show-all').click();
    assert.equal(await activity.count(), 10, 'Show less collapses activity');

    const openMenu = async (row) => {
      await row.click();
      await page.getByTestId('menu-popup').waitFor({ timeout: 5000 });
    };
    const positionedRow = versions.nth(1);
    await positionedRow.evaluate((element) => element.scrollIntoView({ block: 'center' }));
    const positionedRowBox = await positionedRow.boundingBox();
    const positionedPoint = { x: positionedRowBox.x + positionedRowBox.width / 2, y: positionedRowBox.y + positionedRowBox.height / 2 };
    await positionedRow.click();
    const positionedMenuBox = await page.getByTestId('menu-popup').locator(':scope > div').boundingBox();
    const positionedPointerInside = positionedPoint.x >= positionedMenuBox.x && positionedPoint.x <= positionedMenuBox.x + positionedMenuBox.width
      && positionedPoint.y >= positionedMenuBox.y && positionedPoint.y <= positionedMenuBox.y + positionedMenuBox.height;
    assert.equal(positionedPointerInside, false, 'left-click version menu does not cover the pointer');
    assert.ok(positionedMenuBox.y >= positionedPoint.y + 8 || positionedMenuBox.y + positionedMenuBox.height <= positionedPoint.y - 8, 'left-click version menu appears beside the pointer, not centered under it');
    await page.keyboard.press('Escape');
    await page.waitForTimeout(100);

    const contextRow = versions.nth(2);
    await contextRow.evaluate((element) => element.scrollIntoView({ block: 'center' }));
    const contextRowBox = await contextRow.boundingBox();
    const contextPoint = { x: contextRowBox.x + 40, y: contextRowBox.y + 10 };
    await contextRow.click({ button: 'right', position: { x: 40, y: 10 } });
    const contextMenuBox = await page.getByTestId('menu-popup').locator(':scope > div').boundingBox();
    const pointerInsideMenu = contextPoint.x >= contextMenuBox.x && contextPoint.x <= contextMenuBox.x + contextMenuBox.width
      && contextPoint.y >= contextMenuBox.y && contextPoint.y <= contextMenuBox.y + contextMenuBox.height;
    assert.equal(pointerInsideMenu, false, 'context menu does not cover the pointer');
    assert.ok(contextMenuBox.y >= contextPoint.y + 8 || contextMenuBox.y + contextMenuBox.height <= contextPoint.y - 8, 'context menu appears beside, not vertically centered under, the pointer');
    await page.keyboard.press('Escape');
    await page.waitForTimeout(100);

    await openMenu(versions.first());
    const menuOpenRow = versions.first();
    const menuOpenBackground = await menuOpenRow.evaluate((element) => getComputedStyle(element).backgroundColor);
    assert.ok((await menuOpenRow.getAttribute('class')).includes('bg-[var(--bg-active)]'), 'open version menu keeps its row highlighted');
    await page.mouse.move(20, 20);
    await page.waitForTimeout(100);
    assert.equal(await menuOpenRow.evaluate((element) => getComputedStyle(element).backgroundColor), menuOpenBackground, 'version remains highlighted while its menu is open');
    const currentActions = await page.getByTestId('menu-popup').locator('.rc-menu-item').allTextContents();
    assert.ok(!currentActions.some((text) => text.includes('Restore version')), 'Restore is hidden for current version');
    const downloadMenuItem = page.getByTestId('menu-popup').locator('.rc-menu-item').filter({ hasText: 'Download version' });
    await downloadMenuItem.evaluate((element) => element.setAttribute('data-tooltip-delay', '50'));
    await downloadMenuItem.hover();
    await page.waitForTimeout(150);
    assert.equal(await page.getByRole('tooltip').count(), 0, 'menu item does not show a duplicate label tooltip');
    await page.keyboard.press('Escape');
    await page.waitForTimeout(150);
    assert.equal(await page.getByTestId('menu-popup').count(), 0, 'Escape closes version menu');
    assert.ok(await page.locator('button[data-tooltip="Close (Esc)"]').isVisible(), 'Escape does not close viewer');

    const lastRow = versions.last();
    await lastRow.scrollIntoViewIfNeeded();
    await openMenu(lastRow);
    const rect = await page.getByTestId('menu-popup').locator(':scope > div').evaluate((element) => {
      const box = element.getBoundingClientRect();
      return { left: box.left, right: box.right, top: box.top, bottom: box.bottom, width: innerWidth, height: innerHeight };
    });
    assert.ok(rect.left >= 0 && rect.right <= rect.width, 'menu is clamped horizontally');
    assert.ok(rect.top >= 0 && rect.bottom <= rect.height, 'menu is flipped/clamped vertically');
    await page.locator('aside.rc-inspector div.overflow-y-auto').first().evaluate((element) => {
      element.scrollTop += 80;
      element.dispatchEvent(new Event('scroll'));
    });
    await page.waitForTimeout(100);
    assert.equal(await page.getByTestId('menu-popup').count(), 0, 'scroll closes version menu');
    await openMenu(lastRow);
    await page.mouse.click(20, 20);
    await page.waitForTimeout(150);
    assert.equal(await page.getByTestId('menu-popup').count(), 0, 'outside click closes version menu');

    await page.getByTestId('versions-show-all').click();
    const deleteRow = versions.nth(1);
    const countBeforeDelete = await versions.count();
    await openMenu(deleteRow);
    await page.getByTestId('menu-popup').getByText('Delete version', { exact: true }).click();
    const confirm = page.locator('[role="dialog"][aria-labelledby="confirm-dialog-title"]');
    await confirm.waitFor();
    await page.keyboard.press('Escape');
    await page.waitForTimeout(150);
    assert.equal(await confirm.count(), 0, 'Escape closes delete confirmation');
    assert.equal(await versions.count(), countBeforeDelete, 'cancel does not delete');
    assert.ok(await page.locator('button[data-tooltip="Close (Esc)"]').isVisible(), 'delete confirmation does not close viewer');

    await openMenu(deleteRow);
    await page.getByTestId('menu-popup').getByText('Delete version', { exact: true }).click();
    await confirm.getByRole('button', { name: 'Delete', exact: true }).click();
    await page.waitForFunction((count) => document.querySelectorAll('[data-version-current]').length === count - 1, countBeforeDelete);
    assert.ok(!(await page.getByTestId('file-versions').innerText()).includes('Loading versions...'), 'delete refreshes versions');

    // The current version is first and has no Restore action. Select a
    // non-current row explicitly instead of relying on its index after delete.
    const restoreRow = page.locator('[data-version-current="false"]').first();
    const restoreTimestamp = await restoreRow.getAttribute('data-version-timestamp');
    const expectedContent = await versionContent(id, restoreTimestamp);
    const countBeforeRestore = await versions.count();
    const urlBeforeRestore = await page.evaluate(() => location.hash);
    const activityRequestsBeforeRestore = activityRequests.length;
    const activityBeforeRestore = await page.getByTestId('file-activity').innerText();
    await page.route('**/remote.php/dav/versions/**', async (route) => {
      if (route.request().method() === 'MOVE') await new Promise((resolve) => setTimeout(resolve, 300));
      await route.continue();
    });
    await openMenu(restoreRow);
    await page.getByTestId('menu-popup').getByText('Restore version', { exact: true }).click();
    await page.getByTestId('restore-progress').waitFor();
    assert.ok((await page.getByTestId('restore-progress').innerText()).includes('Restoring version'), 'restore shows an inline progress indicator');
    await page.getByTestId('restore-progress').waitFor({ state: 'detached' });
    await page.unroute('**/remote.php/dav/versions/**');
    assert.ok(activityRequests.length > activityRequestsBeforeRestore, 'restore refreshes file activity');
    assert.notEqual(await page.getByTestId('file-activity').innerText(), activityBeforeRestore, 'restore adds new activity entries to the panel');
    await page.waitForTimeout(1500);
    assert.equal(await currentContent(filePath), expectedContent, 'restore copies selected content');
    assert.equal(await versions.count(), countBeforeRestore + 1, 'restore preserves history and adds current version');
    assert.equal(await page.evaluate(() => location.hash), urlBeforeRestore, 'restore preserves viewer URL');
    assert.ok(!(await page.getByTestId('file-versions').innerText()).includes('Loading versions...'), 'restore refreshes versions');

    const sizeValue = page.getByTestId('property-size').locator('span').last();
    assert.equal(await sizeValue.innerText(), '< 1 KB', 'small file size format');
    assert.equal(await sizeValue.evaluate((element) => getComputedStyle(element).textAlign), 'right', 'size is right aligned');
    assert.match(await sizeValue.evaluate((element) => getComputedStyle(element).fontFamily), /mono/i, 'inspector size uses monospace');

    const commandBar = page.getByTestId('inspector-command-bar');
    await commandBar.scrollIntoViewIfNeeded();
    const beforeTag = await commandBar.boundingBox();
    await page.locator('aside.rc-inspector').last().getByRole('button', { name: 'Add', exact: true }).click();
    await page.getByTestId('tag-input').waitFor();
    const afterTag = await commandBar.boundingBox();
    assert.ok(Math.abs(beforeTag.y - afterTag.y) < 1, 'tag editor does not move lower content');
    await page.getByTestId('tag-input').press('Escape');

    await page.locator('button[data-tooltip="Close (Esc)"]').click();
    const renameRow = page.locator(`[data-path="${filePath}"]`);
    await renameRow.click();
    await page.keyboard.press('F2');
    const renameInput = renameRow.locator('input[type="text"]');
    await renameInput.waitFor();
    const renamedPath = `${folder}/renamed-note.txt`;
    const urlBeforeRename = await page.evaluate(() => location.hash);
    await page.evaluate(() => {
      window.__renameEmptyStates = 0;
      window.__renameObserver = new MutationObserver(() => {
        if (document.querySelectorAll('[data-path]').length === 0) window.__renameEmptyStates += 1;
      });
      window.__renameObserver.observe(document.body, { childList: true, subtree: true });
    });
    await renameInput.fill('renamed-note.txt');
    await renameInput.press('Enter');
    await page.waitForTimeout(1200);
    const renamedRow = page.locator(`[data-path="${renamedPath}"]`);
    await renamedRow.waitFor();
    const renameEmptyStates = await page.evaluate(() => {
      window.__renameObserver.disconnect();
      return window.__renameEmptyStates;
    });
    assert.equal(renameEmptyStates, 0, 'rename does not temporarily empty the file list');
    assert.equal(await page.locator(`[data-path="${filePath}"]`).count(), 0, 'old rename path is removed');
    assert.ok((await renamedRow.getAttribute('class')).includes('bg-[var(--accent-soft)]'), 'renamed file stays selected');
    assert.equal(await page.evaluate(() => location.hash), urlBeforeRename, 'rename does not navigate or reload the folder');

    assert.deepEqual(errors, [], 'no browser errors');
    console.log('PASS: version panel, activity, restore/delete, menu, layout and tags');
  } finally {
    await browser.close();
    await request(davPath(folder) + '/', { method: 'DELETE' }).catch(() => {});
  }
}

main().catch((error) => {
  console.error(error);
  process.exit(1);
});
