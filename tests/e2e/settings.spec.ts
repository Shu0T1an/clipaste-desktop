import { test, expect } from 'qa-toolkit/playwright/fixtures';
import { readCssVariable, waitForCssVariable } from 'qa-toolkit/playwright/helpers';
import { DEFAULT_SETTINGS, mockBackend } from './support/clipaste';

/**
 * Settings window (`/?window=settings`).
 *
 * Mocked commands: get_settings, get_storage_stats, update_settings,
 * get_resolved_theme, plugin:event|listen, plugin:event|unlisten.
 */
test.describe('settings window', () => {
  test('renders the setting rows and sends the toggled value to update_settings', async ({
    page,
    tauriMock,
  }) => {
    const { settings } = await mockBackend(page, tauriMock, {
      settings: { copySound: true, launchAtLogin: false },
    });
    await page.goto('/?window=settings');

    await expect(page.locator('.settings-root')).toBeVisible();
    await expect(page.locator('.settings-nav-item')).toHaveCount(5);
    await expect(page.locator('.section-title').first()).toHaveText('启动与语言');

    // launchAtLogin toggle is rendered from the mocked settings.
    const launchToggle = page.getByRole('switch', { name: '开机自动启动 Clipaste' });
    await expect(launchToggle).toHaveAttribute('aria-checked', 'false');

    const soundToggle = page.getByRole('switch', { name: '复制提示音' });
    await expect(soundToggle).toHaveAttribute('aria-checked', 'true');

    await tauriMock.mockCommand('update_settings', { ...settings, copySound: false });
    await soundToggle.click();

    await expect(soundToggle).toHaveAttribute('aria-checked', 'false');
    // The whole settings object is sent back, matching the app's save contract.
    await tauriMock.expectCalledWith('update_settings', { settings: { copySound: false } });

    await tauriMock.expectCalledWith('get_settings');
    await tauriMock.expectCalledWith('get_storage_stats');
  });

  test('switches the theme and reflects the accent colour in the --accent variable', async ({
    page,
    tauriMock,
  }) => {
    const { settings } = await mockBackend(page, tauriMock, {
      settings: { theme: 'light', accentColor: DEFAULT_SETTINGS.accentColor },
    });
    await page.goto('/?window=settings');

    await expect(page.locator('.settings-root')).toHaveAttribute('data-resolved-theme', 'light');
    await expect(page.locator('html')).toHaveAttribute('data-theme', 'light');
    expect(await readCssVariable(page, '--accent')).toBe('#4D80E8');

    // Dark theme: update_settings returns the saved document.
    await tauriMock.mockCommand('update_settings', { ...settings, theme: 'dark' });
    await page.locator('.theme-option', { hasText: '深色' }).click();

    await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
    await expect(page.locator('.settings-root')).toHaveAttribute('data-resolved-theme', 'dark');
    await tauriMock.expectCalledWith('update_settings', { settings: { theme: 'dark' } });

    // Purple accent: the root custom property flips to the new colour.
    await tauriMock.mockCommand('update_settings', {
      ...settings,
      theme: 'dark',
      accentColor: '#7D57E8',
    });
    await page.locator('.accent-dot[title="Purple"]').click();

    await waitForCssVariable(page, '--accent', '#7D57E8');
    await tauriMock.expectCalledWith('update_settings', { settings: { accentColor: '#7D57E8' } });
  });
});
