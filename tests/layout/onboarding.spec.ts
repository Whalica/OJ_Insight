import { expect, test, type Page } from '@playwright/test';
import { installTauriMock } from './mock-tauri';

const guide = (page: Page) => page.getByRole('dialog');
const calls = (page: Page, command: string) => page.evaluate((command) => (window as unknown as { __TAURI_CALLS__: Array<{ command: string; args: Record<string, unknown> }> }).__TAURI_CALLS__.filter((call) => call.command === command), command);

async function openGuide(page: Page) {
  await page.getByRole('navigation').getByRole('button', { name: /^(设置|Settings)$/ }).click();
  await page.locator('.settings-tabs').getByRole('button', { name: /^(个性化|Preferences)/ }).click();
  await page.getByRole('button', { name: /^(开始向导|重新打开向导|Start guide|Reopen guide)$/ }).click();
  await expect(guide(page)).toBeVisible();
}

async function start(page: Page) {
  await page.goto('/');
  await openGuide(page);
  await guide(page).getByRole('button', { name: '开始设置', exact: true }).click();
}

test('manually opened guide saves selected accounts and syncs on request', async ({ page }) => {
  await installTauriMock(page);
  await start(page);
  await expect(guide(page).getByRole('button', { name: '保存并继续' })).toBeDisabled();
  await guide(page).getByLabel('Codeforces · 账号 ID').fill('tourist');
  await guide(page).getByRole('button', { name: 'AtCoder', exact: true }).click();
  await guide(page).getByLabel('AtCoder · 账号 ID').fill('chokudai');
  await guide(page).getByRole('button', { name: '保存并继续' }).click();
  await expect(guide(page).getByRole('heading', { name: '把已有训练记录带进来' })).toBeVisible();
  expect(await calls(page, 'sync_platform')).toHaveLength(0);
  const saved = await calls(page, 'save_all_accounts');
  expect(saved).toHaveLength(1);
  expect(saved[0].args.accounts).toEqual([{ platform: 'codeforces', account: 'tourist', secret: '' }, { platform: 'atcoder', account: 'chokudai', secret: '' }]);
  await guide(page).getByRole('button', { name: '开始同步', exact: true }).click();
  await expect(guide(page).locator('.onboarding-sync-status strong').filter({ hasText: '同步成功' })).toHaveCount(2);
  expect((await calls(page, 'sync_platform')).map((call) => call.args.platform)).toEqual(['codeforces', 'atcoder']);
  await guide(page).getByRole('button', { name: '继续探索' }).click();
  await guide(page).getByRole('button', { name: '进入总览' }).click();
  await expect(guide(page)).toHaveCount(0);
  // Completing the guide must not trigger another startup sync.
  await page.waitForTimeout(300);
  expect(await calls(page, 'sync_platform')).toHaveLength(2);
  await page.reload();
  await expect(guide(page)).toHaveCount(0);
});

test('fresh installs offer the guide only in personalization', async ({ page }) => {
  await installTauriMock(page);
  await page.goto('/');
  await expect(page.locator('.main')).toBeVisible();
  await expect(guide(page)).toHaveCount(0);
  await page.getByRole('navigation').getByRole('button', { name: '设置', exact: true }).click();
  await expect(page.getByRole('button', { name: /开始向导|重新打开向导/ })).toHaveCount(0);
  await page.getByRole('button', { name: '账号设置', exact: true }).click();
  await expect(page.getByRole('button', { name: /开始向导|重新打开向导/ })).toHaveCount(0);
  await openGuide(page);
  await guide(page).getByRole('button', { name: '稍后设置' }).click();
  await expect(guide(page)).toHaveCount(0);
  await openGuide(page);
  await guide(page).getByRole('button', { name: '开始设置' }).click();
  await guide(page).getByRole('button', { name: '稍后连接' }).click();
  await guide(page).getByRole('button', { name: /^题单/ }).click();
  await expect(page.locator('.main').getByRole('heading', { name: '题单', exact: true })).toBeVisible();
  expect(await calls(page, 'save_all_accounts')).toHaveLength(0);
});

test('choosing sync later does not start a background sync when the guide closes', async ({ page }) => {
  await installTauriMock(page);
  await start(page);
  await guide(page).getByLabel('Codeforces · 账号 ID').fill('tourist');
  await guide(page).getByRole('button', { name: '保存并继续' }).click();
  await guide(page).getByRole('button', { name: '稍后同步' }).click();
  await guide(page).getByRole('button', { name: '进入总览' }).click();
  await expect(guide(page)).toHaveCount(0);
  await page.waitForTimeout(300);
  expect(await calls(page, 'sync_platform')).toHaveLength(0);
});

test('upgrading users are not interrupted and replay preserves all existing credentials', async ({ page }) => {
  const accounts = [{ platform: 'qoj' as const, account: 'alice', secret: 'session=private-test-cookie' }, { platform: 'codeforces' as const, account: 'alice', secret: '{"apiKey":"key","apiSecret":"secret"}' }];
  await installTauriMock(page, { accounts });
  await page.addInitScript(() => localStorage.setItem('oj-insight.onboarding', JSON.stringify({ status: 'active', step: 2 })));
  await page.goto('/');
  await expect(page.locator('.main')).toBeVisible();
  await page.getByRole('navigation').getByRole('button', { name: '设置', exact: true }).click();
  await expect(guide(page)).toHaveCount(0);
  await openGuide(page);
  await guide(page).getByRole('button', { name: '开始设置' }).click();
  await guide(page).getByRole('button', { name: 'AtCoder', exact: true }).click();
  await guide(page).getByLabel('AtCoder · 账号 ID').fill('bob');
  await guide(page).getByRole('button', { name: '保存并继续' }).click();
  await expect(guide(page).getByRole('heading', { name: '把已有训练记录带进来' })).toBeVisible();
  expect((await calls(page, 'save_all_accounts'))[0].args.accounts).toEqual([...accounts, { platform: 'atcoder', account: 'bob', secret: '' }]);
});

test('save errors keep inputs and allow retry without advancing', async ({ page }) => {
  await installTauriMock(page);
  await start(page);
  await guide(page).getByLabel('Codeforces · 账号 ID').fill('https://codeforces.com/profile/tourist');
  await guide(page).getByRole('button', { name: '保存并继续' }).click();
  await expect(guide(page).getByRole('alert')).toContainText('不要粘贴完整主页链接');
  await guide(page).getByLabel('Codeforces · 账号 ID').fill('tourist');
  await page.evaluate(() => { (window as unknown as { __TEST_SAVE_FAIL__: boolean }).__TEST_SAVE_FAIL__ = true; });
  await guide(page).getByRole('button', { name: '保存并继续' }).click();
  await expect(guide(page).getByRole('alert')).toContainText('保存失败');
  await expect(guide(page).getByLabel('Codeforces · 账号 ID')).toHaveValue('tourist');
  await page.evaluate(() => { (window as unknown as { __TEST_SAVE_FAIL__: boolean }).__TEST_SAVE_FAIL__ = false; });
  await guide(page).getByRole('button', { name: '保存并继续' }).click();
  await expect(guide(page).getByRole('heading', { name: '把已有训练记录带进来' })).toBeVisible();
});

test('leaving a saved guide closed on restart still allows sync retries', async ({ page }) => {
  await installTauriMock(page, { syncErrors: { codeforces: '网络暂时不可用' }, syncDelay: 500 });
  await page.addInitScript(() => localStorage.setItem('oj-insight.preferences', JSON.stringify({ autoSync: false })));
  await start(page);
  await guide(page).getByLabel('Codeforces · 账号 ID').fill('tourist');
  await guide(page).getByRole('button', { name: '保存并继续' }).click();
  await expect(guide(page).getByRole('heading', { name: '把已有训练记录带进来' })).toBeVisible();
  await page.reload();
  await expect(guide(page)).toHaveCount(0);
  await openGuide(page);
  await guide(page).getByRole('button', { name: '开始设置' }).click();
  await guide(page).getByRole('button', { name: '保存并继续' }).click();
  await expect(guide(page).getByRole('heading', { name: '把已有训练记录带进来' })).toBeVisible();
  expect(await calls(page, 'sync_platform')).toHaveLength(0);
  await guide(page).getByRole('button', { name: '开始同步' }).click();
  await expect(guide(page).getByRole('button', { name: '跳过向导' })).toBeDisabled();
  await page.keyboard.press('Escape');
  await expect(guide(page)).toBeVisible();
  await expect(guide(page).getByText('同步失败，可重试', { exact: true })).toBeVisible();
  await expect(guide(page).getByText('网络暂时不可用', { exact: true })).toBeVisible();
  await guide(page).getByRole('button', { name: '重新同步' }).click();
  await expect(guide(page).getByRole('button', { name: '重新同步' })).toBeEnabled();
  expect(await calls(page, 'sync_platform')).toHaveLength(2);
  await guide(page).getByRole('button', { name: '继续探索' }).click();
  await guide(page).getByRole('button', { name: '进入总览' }).click();
  await expect(guide(page)).toHaveCount(0);
});

test('retrying a refresh after a successful save does not save accounts twice', async ({ page }) => {
  await installTauriMock(page);
  await start(page);
  await guide(page).getByLabel('Codeforces · 账号 ID').fill('tourist');
  await page.evaluate(() => { (window as unknown as { __TEST_REFRESH_FAIL__: boolean }).__TEST_REFRESH_FAIL__ = true; });
  await guide(page).getByRole('button', { name: '保存并继续' }).click();
  await expect(guide(page).getByRole('alert')).toContainText('账号刷新失败');
  await expect(guide(page).getByRole('button', { name: '保存并继续' })).toBeEnabled();
  await page.evaluate(() => { (window as unknown as { __TEST_REFRESH_FAIL__: boolean }).__TEST_REFRESH_FAIL__ = false; });
  await guide(page).getByRole('button', { name: '保存并继续' }).click();
  await expect(guide(page).getByRole('heading', { name: '把已有训练记录带进来' })).toBeVisible();
  expect(await calls(page, 'save_all_accounts')).toHaveLength(1);
});

for (const theme of ['light', 'gray', 'dark']) {
  test(`guide fits a small window with ${theme} theme and large text`, async ({ page }) => {
    await page.setViewportSize({ width: 640, height: 560 });
    await installTauriMock(page);
    await page.goto('/');
    await openGuide(page);
    await expect(guide(page)).toBeVisible();
    await page.evaluate((theme) => { document.documentElement.dataset.theme = theme; document.documentElement.dataset.fontSize = 'xlarge'; }, theme);
    await expect(guide(page).locator('.onboarding-body > p').first()).toHaveCSS('font-size', '18px');
    expect(await guide(page).evaluate((element) => element.scrollWidth <= element.clientWidth + 1)).toBe(true);
    await guide(page).getByRole('button', { name: '开始设置' }).click();
    await expect(guide(page).getByLabel('Codeforces · 账号 ID')).toBeVisible();
    expect(await guide(page).evaluate((element) => element.scrollWidth <= element.clientWidth + 1)).toBe(true);
    await page.keyboard.press('Escape');
    await expect(guide(page)).toHaveCount(0);
  });
}

test.describe('English onboarding', () => {
  test.use({ locale: 'en-US' });
  test('follows the system language and keeps keyboard focus inside the modal', async ({ page }) => {
    await installTauriMock(page);
    await page.goto('/');
    await openGuide(page);
    await expect(guide(page).getByRole('heading', { name: 'Your training, in one place' })).toBeVisible();
    await page.keyboard.press('Tab');
    await expect(guide(page).getByRole('button', { name: 'Skip guide' })).toBeFocused();
    await page.keyboard.press('Shift+Tab');
    await expect(guide(page).getByRole('button', { name: 'Get started' })).toBeFocused();
    for (let i = 0; i < 10; i++) {
      await page.keyboard.press('Tab');
      expect(await page.evaluate(() => !!document.activeElement?.closest('dialog'))).toBe(true);
    }
    await guide(page).getByRole('button', { name: 'Get started' }).click();
    await expect(guide(page).getByLabel('Codeforces · Account ID')).toBeVisible();
    await guide(page).getByRole('button', { name: 'Connect later' }).click();
    await guide(page).getByRole('button', { name: 'Go to Overview' }).click();
    await expect(guide(page)).toHaveCount(0);
  });
});

test('QOJ sign-in in the guide preserves drafts and waits for an explicit sync', async ({ page }) => {
  await page.setViewportSize({ width: 640, height: 560 });
  await installTauriMock(page);
  await page.route('**/__open?*', route => route.fulfill({ body: 'ok' }));
  await start(page);
  const dialog = guide(page);
  const login = dialog.getByRole('button', { name: '打开 QOJ 登录页' });
  await expect(login).toHaveCount(0);
  await dialog.getByRole('button', { name: 'QOJ', exact: true }).click();
  await dialog.getByLabel('QOJ · 账号 ID').fill('sample');
  await expect(dialog.getByText('网页登录状态不会自动带入应用。')).toBeVisible();
  const request = page.waitForRequest('**/__open?*');
  await login.click();
  expect(new URL((await request).url()).searchParams.get('url')).toBe('https://qoj.ac/login');
  await expect(dialog.getByLabel('QOJ · 账号 ID')).toHaveValue('sample');
  const field = dialog.getByLabel('Cookie（同步和 VP 复盘必填）');
  await expect(field).toHaveValue('');
  await expect(field).toHaveAttribute('type', 'password');
  await field.fill('mock-only');
  await dialog.getByRole('button', { name: 'AtCoder', exact: true }).click();
  await expect(login).toHaveCount(0);
  await dialog.getByRole('button', { name: /^QOJ\s*已填写$/ }).click();
  await expect(field).toHaveValue('mock-only');
  expect(await dialog.evaluate(element => element.scrollWidth <= element.clientWidth + 1)).toBe(true);
  expect(await calls(page, 'save_all_accounts')).toHaveLength(0);
  await dialog.getByRole('button', { name: '保存并继续' }).click();
  await expect(dialog.getByRole('button', { name: '开始同步', exact: true })).toBeVisible();
  expect((await calls(page, 'save_all_accounts'))[0].args.accounts).toEqual([{ platform: 'qoj', account: 'sample', secret: 'mock-only' }]);
  expect(await calls(page, 'sync_platform')).toHaveLength(0);
  await dialog.getByRole('button', { name: '开始同步', exact: true }).click();
  await expect(dialog.locator('.onboarding-sync-status strong')).toHaveText('同步成功');
  expect(await calls(page, 'sync_platform')).toHaveLength(1);
});
