import { test, expect } from 'qa-toolkit/playwright/fixtures';
import { expectAllVisible } from 'qa-toolkit/playwright/helpers';
import { HISTORY_ITEMS, mockBackend } from './support/clipaste';

/**
 * Panel rendering against a mocked Rust backend.
 *
 * Mocked commands: get_settings, get_resolved_theme, list_items,
 * plugin:event|listen, plugin:event|unlisten.
 */
test.describe('history panel', () => {
  test('renders mocked cards with type labels and the source application', async ({
    page,
    tauriMock,
  }) => {
    await mockBackend(page, tauriMock, { items: HISTORY_ITEMS });
    await page.goto('/');

    const cards = page.locator('.clip-card');
    await expect(cards).toHaveCount(3);
    await expectAllVisible(cards);

    // One card per content type; the card header is "<source app> · <type label>".
    await expect(cards.nth(0)).toHaveAttribute('data-card-id', 'item-text');
    await expect(cards.nth(1)).toHaveAttribute('data-card-id', 'item-link');
    await expect(cards.nth(2)).toHaveAttribute('data-card-id', 'item-image');

    await expect(page.locator('.card-header-title').nth(0)).toHaveText('记事本 · 文本');
    await expect(page.locator('.card-header-title').nth(1)).toHaveText('Chrome · 链接');
    await expect(page.locator('.card-header-title').nth(2)).toHaveText('截图工具 · 图片');

    // Source application name is also exposed on the app badge (tooltip/alt text).
    await expect(page.locator('.app-icon-badge').nth(0)).toHaveAttribute('title', '记事本');
    await expect(page.locator('.app-icon-badge').nth(1)).toHaveAttribute('title', 'Chrome');
    await expect(page.locator('.app-icon-badge').nth(2)).toHaveAttribute('title', '截图工具');

    // Type specific bodies: text preview, link pill/domain, image size tag.
    await expect(page.locator('.text-preview')).toHaveText(
      'Clipaste keeps the last 500 clipboard entries.',
    );
    await expect(page.locator('.link-pill-text')).toHaveText(
      'https://github.com/Shu0T1an/clipaste-desktop',
    );
    await expect(page.locator('.link-domain')).toHaveText('github.com');
    await expect(page.locator('.image-dim-tag')).toHaveText('1024 × 768');

    // The frontend asked the (mocked) backend for the default history page.
    await tauriMock.expectCalledWith('list_items', {
      query: { filter: 'all', search: null, limit: 120, offset: 0 },
    });
    await tauriMock.expectCalledWith('get_settings');
    await tauriMock.expectCalledWith('get_resolved_theme');
  });

  test('shows the empty state when the backend returns no rows', async ({ page, tauriMock }) => {
    await mockBackend(page, tauriMock, { items: [] });
    await page.goto('/');

    await expect(page.locator('.clip-card')).toHaveCount(0);
    await expect(page.locator('.empty-title')).toHaveText('暂无剪贴板历史');
  });
});
