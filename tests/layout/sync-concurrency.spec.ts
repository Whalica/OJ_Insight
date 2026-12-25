import { expect, test } from '@playwright/test';
import { installTauriMock } from './mock-tauri';

test('sync all refills two slots and reports failures in platform order', async ({ page }) => {
  await installTauriMock(page, {
    accounts: (['codeforces', 'atcoder', 'qoj'] as const).map(platform => ({ platform, account: 'sample', secret: '' })),
    syncErrors: { codeforces: 'CF failed', atcoder: 'AtCoder failed' },
  });
  await page.addInitScript(() => localStorage.setItem('oj-insight.preferences', JSON.stringify({ autoSync: false })));
  await page.goto('/');
  await page.evaluate(() => {
    const host = window as unknown as {
      __TAURI_INTERNALS__: { invoke: (cmd: string, args: Record<string, unknown>) => Promise<unknown> };
      pending: Record<string, () => void>;
    };
    const invoke = host.__TAURI_INTERNALS__.invoke;
    host.pending = {};
    host.__TAURI_INTERNALS__.invoke = async (cmd, args) => {
      if (cmd === 'sync_platform') {
        const platform = String(args.platform);
        await new Promise<void>(resolve => { host.pending[platform] = resolve; });
        delete host.pending[platform];
      }
      return invoke(cmd, args);
    };
  });
  const pending = () => page.evaluate(() => Object.keys((window as any).pending));
  const finish = (platform: string) => page.evaluate(key => (window as any).pending[key](), platform);
  await page.getByRole('button', { name: '同步全部', exact: true }).click();
  await expect.poll(pending).toEqual(['codeforces', 'atcoder']);
  await finish('atcoder');
  await expect.poll(pending).toEqual(['codeforces', 'qoj']);
  await finish('qoj');
  await expect(page.locator('.sync-banner')).toContainText('2 / 3');
  await finish('codeforces');
  await expect(page.getByText(/同步完成：1 个平台成功.*失败 2.*CF failed.*AtCoder failed/)).toBeVisible();
});
