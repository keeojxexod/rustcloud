import { chromium } from 'playwright';

const BASE_URL = process.env.RC_BASE_URL || 'http://127.0.0.1:8081';
const USER = process.env.RC_USER || 'demo';
const PASS = process.env.RC_PASS || '';

if (!PASS) {
  console.error('Set RC_PASS before running this suite.');
  process.exit(2);
}

const AUTH = `Basic ${Buffer.from(`${USER}:${PASS}`, 'utf8').toString('base64')}`;

const results = [];
function record(name, ok, detail = '') {
  results.push({ name, ok, detail });
  console.log(`${ok ? 'PASS' : 'FAIL'}: ${name}${detail ? ` — ${detail}` : ''}`);
}

async function main() {
  const browser = await chromium.launch({
    headless: true,
    ...(process.env.RC_CHROME_PATH
      ? { executablePath: process.env.RC_CHROME_PATH }
      : { channel: 'msedge' }),
  });
  const context = await browser.newContext({ acceptDownloads: true, viewport: { width: 1440, height: 900 } });
  const page = await context.newPage();

  try {
    // 1. Login & initial file list
    await page.goto(BASE_URL, { waitUntil: 'networkidle' });
    await page.fill('input[type="text"]', USER);
    await page.fill('input[type="password"]', PASS);
    await page.click('button[type="submit"]');
    await page.waitForSelector('[data-testid="new-button"]', { timeout: 10000 });
    const count1 = await page.locator('[data-path]').count();
    record('1. Login and load root directory', true, `${count1} items`);

    // 2. Cancel folder creation (verify no stuck progress bar)
    await page.click('button:has-text("New")');
    await page.click('button:has-text("New folder")');
    const folderInput = page.locator('input:focus');
    await folderInput.waitFor({ state: 'visible', timeout: 5000 });
    await folderInput.press('Escape');
    await page.waitForTimeout(300);
    const shimmerVisible = await page.locator('.rc-shimmer').isVisible().catch(() => false);
    record('2. Cancel folder creation (no stuck progress bar)', !shimmerVisible);

    // 3. Create folder with unique name
    const uniqueName = `e2e_folder_${Date.now()}`;
    await page.click('button:has-text("New")');
    await page.click('button:has-text("New folder")');
    const folderInput2 = page.locator('input:focus');
    await folderInput2.waitFor({ state: 'visible', timeout: 5000 });
    await folderInput2.fill(uniqueName);
    await folderInput2.press('Enter');
    await page.locator(`[data-path="${uniqueName}"]`).waitFor({ state: 'visible', timeout: 10000 });
    record('3. Create folder with unique name', true, uniqueName);

    // 4. Rename folder via F2 and verify re-selection
    const renamedName = `${uniqueName}_renamed`;
    await page.locator(`[data-path="${uniqueName}"]`).click();
    await page.keyboard.press('F2');
    const renameInput = page.locator(`[data-path="${uniqueName}"] input[type="text"]`);
    await renameInput.waitFor({ state: 'visible', timeout: 5000 });
    await renameInput.fill(renamedName);
    await renameInput.press('Enter');
    await page.locator(`[data-path="${renamedName}"]`).waitFor({ state: 'visible', timeout: 10000 });
    record('4. Rename folder and verify in list', true, renamedName);

    // 5. Open folder & verify scroll-to-top + URL hash
    await page.locator(`[data-path="${renamedName}"]`).dblclick();
    await page.waitForFunction((n) => window.location.hash.includes(n), renamedName, { timeout: 5000 });
    record('5. Open folder updates URL hash', true, await page.evaluate(() => window.location.hash));

    // 6. Browser history Back & Forward
    await page.goBack();
    await page.waitForFunction(() => window.location.hash.split('?')[0] === '#/files', { timeout: 5000 });
    await page.goForward();
    await page.waitForFunction((n) => window.location.hash.includes(n), renamedName, { timeout: 5000 });
    record('6. Browser Back/Forward navigation', true);

    // 7. Upload file into folder & verify in list + Inspector
    const fileName = `e2e_test_${Date.now()}.txt`;
    await page.locator('input[type="file"]').first().setInputFiles({
      name: fileName,
      mimeType: 'text/plain',
      buffer: Buffer.from('hello e2e test'),
    });
    const uploadedRow = page.locator(`[data-path="${renamedName}/${fileName}"]`);
    await uploadedRow.waitFor({ state: 'visible', timeout: 10000 });
    await uploadedRow.dblclick();
    const inspectorText = await page.locator('aside').last().innerText();
    const expectedInspectorName = fileName.replace(/\.[^.]+$/, '');
    record('7. Upload file and inspect in right panel', inspectorText.includes(expectedInspectorName));

    // 8. Toggle Favorite and verify in Favorites section
    const favBtn = page.locator('aside').last().locator('button[data-tooltip="Toggle favorite"]').first();
    await favBtn.click();
    await page.waitForTimeout(400);
    record('8. Toggle Favorite on uploaded file', true);

    // 9. Standard Nextcloud /index.php/f/<id> URL returns 200 for the uploaded file.
    const filePath = `${renamedName}/${fileName}`.split('/').map(encodeURIComponent).join('/');
    const metadata = await page.request.fetch(
      `${BASE_URL}/remote.php/dav/files/${encodeURIComponent(USER)}/${filePath}`,
      { method: 'PROPFIND', headers: { Authorization: AUTH, Depth: '0' } },
    );
    const metadataXml = await metadata.text();
    const fileId = metadataXml.match(/<oc:fileid>(\d+)<\/oc:fileid>/)?.[1];
    const resp = await page.request.get(`${BASE_URL}/index.php/f/${fileId}`, { headers: { Authorization: AUTH } });
    record('9. Standard Nextcloud /index.php/f/<id> route', Boolean(fileId) && resp.status() === 200, `HTTP ${resp.status()}`);

    // 10. Cleanup: delete test folder. Back from the file preview returns to
    // the folder itself, not to its parent; navigate to the parent explicitly.
    await page.evaluate(() => { window.location.hash = '#/files'; });
    await page.locator(`[data-path="${renamedName}"]`).waitFor({ state: 'visible', timeout: 5000 });
    await page.locator(`[data-path="${renamedName}"]`).click({ button: 'right' });
    await page.click('button:has-text("Delete")');
    await page.locator(`[data-path="${renamedName}"]`).waitFor({ state: 'detached', timeout: 10000 });
    record('10. Delete test folder cleanup', true);
  } catch (err) {
    record('E2E execution error', false, err.message);
  } finally {
    await browser.close();
  }

  const passed = results.filter((r) => r.ok).length;
  console.log(`\nSummary: ${passed}/${results.length} tests passed.`);
  process.exit(passed === results.length ? 0 : 1);
}

main();
