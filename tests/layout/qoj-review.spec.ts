import { expect, test } from '@playwright/test';
import { installTauriMock } from './mock-tauri';

test('QOJ VP uses the selected account and clears outdated previews', async ({ page }) => {
  await page.setViewportSize({ width: 1170, height: 825 });
  await page.addInitScript(() => {
    localStorage.setItem('oj-insight.preferences', JSON.stringify({ theme: 'gray', autoSync: false, autoCheckUpdates: false, startupPage: 'last' }));
    localStorage.setItem('oj-insight.last-page', 'contest-review');
  });
  await installTauriMock(page, {
    accounts: [{ platform: 'qoj', account: 'sample', secret: '' }, { platform: 'qoj', account: 'team', secret: '' }],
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

test('QOJ browser login fills the locally read Chrome cookie', async ({ page }) => {
  await page.setViewportSize({ width: 1170, height: 825 });
  await installTauriMock(page, { accounts: [{ platform: 'qoj', account: 'sample', secret: '' }] });
  await page.addInitScript(() => localStorage.setItem('oj-insight.preferences', JSON.stringify({ theme: 'gray', autoSync: false, autoCheckUpdates: false })));
  await page.goto('/');
  await page.getByRole('navigation').getByRole('button', { name: '设置', exact: true }).click();
  await page.getByRole('button', { name: '账号设置' }).click();
  const login = page.getByRole('button', { name: '浏览器登录', exact: true });
  await login.click();
  await page.getByRole('button', { name: '读取浏览器 Cookie · sample' }).click();
  const cookie = '__Host-UOJSESSID=sample-session; __Host-UOJREMEMBER=sample-remember';
  await expect(page.getByText('已填入 Chrome 中的 QOJ 登录 Cookie，请保存账号。')).toBeVisible();
  await expect(page.getByLabel('QOJ Cookie 1')).toHaveValue(cookie);
  await expect(page.getByLabel('QOJ ID 1')).toHaveValue('sample');
  const commands = await page.evaluate(() => (window as any).__TAURI_CALLS__.filter((call: any) => ['open_qoj_login', 'import_qoj_cookie', 'check_qoj_login'].includes(call.command)));
  expect(commands.map((call: any) => call.command)).toEqual(['open_qoj_login', 'import_qoj_cookie']);
  expect(commands[1].args).toEqual({ account: 'sample' });
  await expect(page.locator('.toast')).toHaveCount(0, { timeout: 6000 });
  await page.mouse.move(0, 0);
  await login.locator('xpath=ancestor::article').screenshot({ path: test.info().outputPath('login.png') });
  await page.getByRole('button', { name: '保存账号' }).click();
  await expect.poll(async () => page.evaluate(() => (window as any).__TAURI_CALLS__.filter((call: any) => call.command === 'save_all_accounts').at(-1)?.args.accounts?.[0]?.secret)).toBe(cookie);
});

test('QOJ reader exports supported cells and paging without form fields or unrelated links', async ({ page }) => {
  const { readFileSync } = await import('node:fs');
  const script = readFileSync('src-tauri/src/sync/qoj_page.js', 'utf8');
  const url = 'https://qoj.ac/submissions?page=1';
  await page.route('https://qoj.ac/**', route => {
    const path = new URL(route.request().url()).pathname;
    if (path === '/challenge') return route.fulfill({ contentType: 'text/html', body: '<title>Just a moment...</title><div id="challenge-error-text">checking</div>' });
    if (path === '/login') return route.fulfill({ contentType: 'text/html', body: '<title>Login - QOJ.ac</title><form><input type="password" name="password"></form>' });
    return route.fulfill({ contentType: 'text/html', body: `
    <ul role="tablist"><li><a class="uoj-username" href="/user/profile/sample">sample</a></li></ul>
    <table><tr><td><a href="/submission/42?irrelevant=skip">#42</a></td><td>AC ✓</td>
    <td><a href="/user/profile/sample">sample</a><sup><a href="/contest/7">#</a></sup></td>
    <td><form><input value="skip"></form></td></tr></table>
    <a href="?page=2&irrelevant=skip">next</a><a href="/logout">skip</a>` });
  });
  await page.goto(url);
  const result = await page.evaluate('(' + script + ')(location.href)') as { owner: string; html: string };
  expect(result.owner).toBe('sample');
  expect(result).toMatchObject({ challenge: false, login: false });
  expect(result.html).toContain('href="/submission/42"');
  expect(result.html).toContain('href="/contest/7"');
  expect(result.html).toContain('href="?page=2"');
  expect(result.html).not.toContain('skip');
  expect(await page.evaluate('(' + script + ')(location.href+"2")')).toBeNull();
  await page.goto('https://qoj.ac/challenge');
  expect(await page.evaluate('(' + script + ')(location.href)')).toMatchObject({ challenge: true, owner: '', html: '' });
  await page.goto('https://qoj.ac/login');
  expect(await page.evaluate('(' + script + ')(location.href)')).toMatchObject({ login: true, challenge: false, owner: '', html: '' });
});
