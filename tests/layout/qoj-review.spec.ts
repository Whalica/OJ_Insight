import { expect, test } from '@playwright/test';
import { installTauriMock } from './mock-tauri';

test('QOJ VP uses the selected account and clears outdated previews', async ({ page }) => {
  await page.setViewportSize({ width: 1170, height: 825 });
  await page.addInitScript(() => {
    localStorage.setItem('oj-insight.preferences', JSON.stringify({ theme: 'gray', autoSync: false, autoCheckUpdates: false, startupPage: 'last' }));
    localStorage.setItem('oj-insight.last-page', 'contest-review');
  });
  await installTauriMock(page, {
    accounts: [{ platform: 'qoj', account: 'sample', secret: 'mock-only' }, { platform: 'qoj', account: 'team', secret: 'mock-only' }],
    contestReview: {
      platform: 'qoj', contestId: '7', contestName: 'Sample Cup', contestUrl: 'https://qoj.ac/contest/7',
      account: 'sample', startEpoch: 1767225600, durationSeconds: null, problemCount: 12, submissionCount: 7,
      codeAvailable: true, completeness: 'partial', notes: ['未提供 VP 排名、罚时和总时长。'],
    },
  });
  await page.goto('/');
  await page.getByRole('button', { name: 'QOJ VP 复盘' }).click();
  const check = page.getByRole('button', { name: '检查比赛', exact: true });
  await expect(check).toBeDisabled();
  await page.getByPlaceholder('例如 2513 或 QOJ 比赛链接').fill('https://qoj.ac/contest/7');
  await check.click();
  await expect(page.getByRole('heading', { name: 'Sample Cup' })).toBeVisible();
  await expect(page.locator('.review-preview')).toContainText('08:00:00');
  await expect(page.locator('.review-preview')).toContainText('部分可用');
  await expect(page.locator('.review-form input[type=password]')).toHaveCount(0);
  await page.mouse.move(0,0);
  await page.screenshot({ path: test.info().outputPath('vp-preview.png') });
  await page.getByRole('checkbox', { name: /包含赛后补题/ }).check();
  await expect(page.locator('.review-preview.ready')).toHaveCount(0);
  await page.getByRole('combobox', { name: '账号' }).selectOption('team');
  await check.click();
  const calls = await page.evaluate(() => (window as any).__TAURI_CALLS__.filter((call: any) => call.command === 'inspect_contest_review'));
  expect(calls.map((call: any) => call.args)).toEqual([
    { platform: 'qoj', account: 'sample', contestInput: 'https://qoj.ac/contest/7', includePostContest: false },
    { platform: 'qoj', account: 'team', contestInput: 'https://qoj.ac/contest/7', includePostContest: true },
  ]);
  await page.setViewportSize({ width: 1040, height: 680 });
  for (const theme of ['gray', 'dark', 'light']) {
    await page.evaluate(value => { document.documentElement.dataset.theme = value; }, theme);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
    await expect(page.getByRole('button', { name: '生成复盘包' })).toBeVisible();
  }
  await page.getByRole('button', { name: '正式比赛复盘' }).click();
  await expect(page.getByPlaceholder('例如 abc380 或比赛链接')).toHaveValue('');
});

test('QOJ browser button opens only the official login page without changing the form', async ({ page }) => {
  await page.setViewportSize({ width: 1040, height: 680 });
  await installTauriMock(page, { accounts: [{ platform: 'qoj', account: 'sample', secret: '' }] });
  await page.addInitScript(() => localStorage.setItem('oj-insight.preferences', JSON.stringify({ autoSync: false, autoCheckUpdates: false })));
  await page.route('**/__open?*', route => route.fulfill({ body: 'ok' }));
  await page.goto('/');
  await page.getByRole('navigation').getByRole('button', { name: '设置', exact: true }).click();
  await page.getByRole('button', { name: '账号设置' }).click();
  const request = page.waitForRequest('**/__open?*');
  await page.getByRole('button', { name: '打开 QOJ 登录页' }).click();
  expect(new URL((await request).url()).searchParams.get('url')).toBe('https://qoj.ac/login');
  await expect(page.getByLabel('QOJ ID 1')).toHaveValue('sample');
  await expect(page.getByLabel('QOJ Cookie 1')).toHaveValue('');
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
});

test('QOJ VP directs incomplete accounts to account settings before checking', async ({ page }) => {
  await installTauriMock(page, { accounts: [{ platform: 'qoj', account: 'sample', secret: '' }] });
  await page.addInitScript(() => {
    localStorage.setItem('oj-insight.preferences', JSON.stringify({ autoSync: false, autoCheckUpdates: false, startupPage: 'last' }));
    localStorage.setItem('oj-insight.last-page', 'contest-review');
  });
  await page.goto('/');
  await page.getByRole('button', { name: 'QOJ VP 复盘' }).click();
  await page.getByPlaceholder('例如 2513 或 QOJ 比赛链接').fill('7');
  await expect(page.getByRole('button', { name: '检查比赛', exact: true })).toBeDisabled();
  await expect(page.locator('.review-login-status')).toBeVisible();
  await page.getByRole('button', { name: '前往配置' }).click();
  await expect(page.getByLabel('QOJ ID 1')).toHaveValue('sample');
  await expect(page.getByRole('button', { name: '打开 QOJ 登录页' })).toBeVisible();
});
