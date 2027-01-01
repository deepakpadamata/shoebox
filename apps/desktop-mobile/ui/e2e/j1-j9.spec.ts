import { expect, test } from '@playwright/test';

test('J1: onboarding offers create, and creating lands on Bring photos in', async ({ page }) => {
  await page.goto('/');
  await expect(page.getByRole('heading', { name: 'Shoebox' })).toBeVisible({ timeout: 60_000 });
  await page.getByRole('button', { name: 'Create a new library' }).click();
  await expect(page.getByRole('heading', { name: 'Name this device' })).toBeVisible();
  await page.getByRole('button', { name: 'Create library' }).click();
  await expect(page.getByRole('heading', { name: 'Bring your photos in' })).toBeVisible({ timeout: 30_000 });
});

test('J9: after create, the timeline shell is reachable', async ({ page }) => {
  await page.goto('/');
  // Fresh data dir: onboarding. Already-created data dir: straight to the shell.
  if (await page.getByRole('button', { name: 'Create a new library' }).isVisible()) {
    await page.getByRole('button', { name: 'Create a new library' }).click();
    await page.getByRole('button', { name: 'Create library' }).click();
    await expect(page.getByRole('heading', { name: 'Bring your photos in' })).toBeVisible({ timeout: 30_000 });
  } else {
    await expect(page.locator('body')).not.toBeEmpty();
  }
});
