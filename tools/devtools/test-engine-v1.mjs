// Run after starting dev/app/preview/serve.mjs. Uses only visible UI and a file chooser.
import assert from 'node:assert/strict';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { chromium } from 'playwright-core';

const browser = await chromium.launch({
  channel: 'chrome',
  headless: true,
  args: ['--mute-audio'],
});
const dir = await mkdtemp(join(tmpdir(), 'mog-browser-'));
try {
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  page.setDefaultTimeout(12000);
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  page.on('requestfailed', (request) => errors.push(request.url()));
  const formula = page.getByTestId('formula-bar-input');
  const name = page.getByTestId('name-box');
  const waitForCell = async (address, value) => {
    await page.waitForFunction(
      ([addr, expected]) => {
        const address = document.querySelector('[data-testid=name-box]');
        const input = document.querySelector('[data-testid=formula-bar-input]');
        return address?.value === addr && input?.value === expected;
      },
      [address, value],
    );
    assert.equal(await name.getAttribute('value'), address);
    assert.equal(await formula.inputValue(), value);
  };
  const choose = async (path) => {
    const picker = page.waitForEvent('filechooser');
    await page.getByRole('button', { name: 'Open .xlsx' }).click();
    await (await picker).setFiles(path);
  };
  const save = async (action, file) => {
    const event = page.waitForEvent('download');
    await action();
    const download = await event;
    await download.saveAs(join(dir, file));
    assert.equal(await download.failure(), null);
  };

  await page.goto('https://127.0.0.1:3917/');
  await page.locator('#save:enabled').waitFor();
  await page.mouse.click(265, 436);
  await waitForCell('C8', '1850000');
  await page.keyboard.type('2850000');
  await page.keyboard.press('Enter');
  await page.getByText('Unsaved changes').waitFor();
  await page.mouse.click(268, 781);
  await waitForCell('C18', '=SUM(C8:C17)');
  await save(() => page.locator('#save').click(), 'roundtrip.xlsx');
  await choose(join(dir, 'roundtrip.xlsx'));
  await page.locator('#filename').filter({ hasText: 'roundtrip.xlsx' }).waitFor();
  await page.mouse.click(265, 436);
  await waitForCell('C8', '2850000');
  await page.mouse.click(265, 781);
  await waitForCell('C18', '=SUM(C8:C17)');

  // Save before pressing Enter. The exported workbook must include the edit.
  await page.mouse.click(265, 436);
  await page.keyboard.type('3000000');
  await save(() => page.locator('#save').click(), 'mid-edit.xlsx');
  await choose(join(dir, 'mid-edit.xlsx'));
  await page.locator('#filename').filter({ hasText: 'mid-edit.xlsx' }).waitFor();
  await page.mouse.click(265, 436);
  await waitForCell('C8', '3000000');

  await page.getByText('Data', { exact: true }).last().click();
  await page.mouse.move(300, 400);
  await page.mouse.wheel(0, 420);
  await page.waitForTimeout(350);
  await page.mouse.click(80, 285);
  const address = await name.getAttribute('value');
  assert.ok(Number(address.replace(/^[A-Z]+/, '')) > 6, 'The wheel should change the visible rows');
  await page.keyboard.type('725');
  await page.keyboard.press('Enter');
  await page.getByText('Unsaved changes').waitFor();
  await save(() => page.keyboard.press('ControlOrMeta+s'), 'keyboard.xlsx');
  assert.deepEqual(errors, []);
  console.log(
    'Passed: XLSX open, edit, formula, download, reopen, sheet switch, scroll and keyboard save.',
  );
} finally {
  await browser.close();
  await rm(dir, { recursive: true, force: true });
}
