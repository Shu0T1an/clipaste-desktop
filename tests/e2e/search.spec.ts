import { test, expect } from 'qa-toolkit/playwright/fixtures';
import { mockBackend } from './support/clipaste';

/**
 * Search behaviour against a mocked backend.
 *
 * Mocked commands: get_settings, get_resolved_theme, list_items,
 * plugin:event|listen, plugin:event|unlisten.
 *
 * The real backend does the filtering, so the specs swap the `list_items`
 * handler between the full history and the filtered result set while typing.
 */
test.describe('search', () => {
  test('filters the history, highlights the keyword and restores on Escape', async ({
    page,
    tauriMock,
  }) => {
    const { items } = await mockBackend(page, tauriMock);
    await page.goto('/');
    await expect(page.locator('.clip-card')).toHaveCount(3);

    // Search results come from the backend: serve the filtered history next.
    const filtered = items.filter((entry) => entry.textPreview.includes('github'));
    await tauriMock.mockCommand('list_items', filtered);

    // Type straight into the panel (type-to-search focuses the input).
    await page.keyboard.type('github');

    const searchInput = page.locator('.search-input');
    await expect(searchInput).toHaveValue('github');

    await expect(page.locator('.clip-card')).toHaveCount(1);
    await expect(page.locator('.clip-card')).toHaveAttribute('data-card-id', 'item-link');

    const highlighted = page.locator('mark.search-mark');
    await expect(highlighted).toHaveCount(1);
    await expect(highlighted).toHaveText(/github/i);

    await tauriMock.expectCalledWith('list_items', { query: { search: 'github' } });
    await tauriMock.expectCalledWith('list_items', { query: { filter: 'all' } });

    // Escape clears the query and the full history comes back.
    await tauriMock.mockCommand('list_items', items);
    await page.keyboard.press('Escape');

    await expect(searchInput).toHaveValue('');
    await expect(page.locator('.clip-card')).toHaveCount(3);
    await expect(page.locator('mark.search-mark')).toHaveCount(0);
    await tauriMock.expectCalledWith('list_items', { query: { search: null } });
  });

  test('renders the empty result state for an unmatched query', async ({ page, tauriMock }) => {
    await mockBackend(page, tauriMock);
    await page.goto('/');
    await expect(page.locator('.clip-card')).toHaveCount(3);

    await tauriMock.mockCommand('list_items', []);
    await page.keyboard.type('zzz');

    await expect(page.locator('.clip-card')).toHaveCount(0);
    await expect(page.locator('.empty-title')).toHaveText('没有匹配的剪贴板记录');
    await expect(page.locator('.empty-subtitle')).toContainText('试试更换关键词');
  });
});
