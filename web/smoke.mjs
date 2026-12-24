import assert from 'node:assert/strict';
import { chromium } from 'playwright';

const BASE_URL = process.env.RUSTCLOUD_URL || 'http://localhost:8080';
const CHROME_PATH = process.env.CHROME_PATH || 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';

const browser = await chromium.launch({ executablePath: CHROME_PATH });

try {
  // 1. Find a public folder share token via authenticated API
  const authHeader = 'Basic ' + Buffer.from('demo:@8F8hy234!!!').toString('base64');
  const sharesRes = await fetch(`${BASE_URL}/ocs/v2.php/apps/files_sharing/api/v1/shares?format=json`, {
    headers: { Authorization: authHeader, 'OCS-APIRequest': 'true' },
  });
  assert.equal(sharesRes.status, 200, 'OCS shares API must return 200');
  const sharesJson = await sharesRes.json();
  const linkShare = (sharesJson?.ocs?.data || []).find((s) => s.share_type === 3 && s.token && s.item_type === 'folder');
  assert.ok(linkShare, 'At least one public folder share must exist');

  // 2. Incognito public share smoke test
  const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  const page = await ctx.newPage();

  await page.goto(`${BASE_URL}/s/${linkShare.token}`, { waitUntil: 'networkidle' });
  await page.waitForTimeout(1000);

  assert.equal(await page.locator('input[type="password"]').count(), 0, 'No login screen in public share');
  const rows = page.locator('[data-path]');
  const rowCount = await rows.count();
  assert.ok(rowCount > 0, 'Public share folder must list items');

  // Context menu must omit Favorites & Share
  await rows.first().click({ button: 'right' });
  await page.waitForTimeout(200);
  const ctxItems = await page.locator('.rc-menu-item').allInnerTexts();
  assert.ok(!ctxItems.some((t) => /favorite|share/i.test(t)), 'Public context menu must omit Favorites & Share');
  await page.keyboard.press('Escape');
  await page.waitForTimeout(200);

  // Selection pill must omit Share
  await rows.first().click();
  await page.waitForTimeout(150);
  await page.keyboard.press('Space');
  await page.waitForTimeout(250);
  const pillText = await page.locator('[data-testid="selection-panel"]').innerText();
  assert.ok(/selected/i.test(pillText) && !/share/i.test(pillText), 'Selection pill must show count without Share');
  await page.locator('[data-testid="selection-panel"] button').first().click();

  // Open image in Lightbox, verify full-screen (no Topbar), reload deep-link, test ArrowRight & Back hover
  const imgRows = page.locator('[data-path$=".jpg"], [data-path$=".jpeg"], [data-path$=".png"]');
  if (await imgRows.count() >= 2) {
    const expectedPath = await imgRows.nth(1).getAttribute('data-path');
    await imgRows.nth(1).dblclick();
    await page.waitForTimeout(800);

    const viewerName = await page.locator('button[aria-label="Back"] + span').first().innerText();
    assert.ok(expectedPath.endsWith(viewerName), 'Viewer must open clicked image');
    assert.equal(await page.locator('nav[aria-label="File path"]').isVisible().catch(() => false), false, 'Topbar hidden in public viewer');

    // Deep-link reload
    await page.reload({ waitUntil: 'networkidle' });
    await page.waitForTimeout(1000);
    const reloadedName = await page.locator('button[aria-label="Back"] + span').first().innerText();
    assert.equal(reloadedName, viewerName, 'Reloading deep-link must open exact same file');

    // Background click + ArrowRight
    await page.mouse.click(200, 400);
    await page.waitForTimeout(150);
    await page.keyboard.press('ArrowRight');
    await page.waitForTimeout(400);
    const nextName = await page.locator('button[aria-label="Back"] + span').first().innerText();
    assert.notEqual(nextName, reloadedName, 'ArrowRight must advance after clicking viewer background');

    // Back button hover feedback
    const backBtn = page.locator('button[aria-label="Back"]').first();
    const normalBorder = await backBtn.evaluate((el) => getComputedStyle(el).borderColor);
    await backBtn.hover();
    await page.waitForTimeout(200);
    const hoverBorder = await backBtn.evaluate((el) => getComputedStyle(el).borderColor);
    assert.notEqual(hoverBorder, normalBorder, 'Back button border must visibly change on hover');
  }

  await ctx.close();
  console.log('ALL SMOKE CHECKS PASSED');
} finally {
  await browser.close();
}
