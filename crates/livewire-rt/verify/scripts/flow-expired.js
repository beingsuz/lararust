const { chromium } = require('playwright');
const base = process.argv[2];
(async () => {
  const browser = await chromium.launch();
  const context = await browser.newContext();
  const page = await context.newPage();
  const dialogs = [];
  const statuses = [];
  let navigations = 0;
  page.on('dialog', async d => { dialogs.push(d.message()); await d.dismiss(); });
  page.on('response', r => { if (r.url().includes('/paymenter/update')) statuses.push(r.status()); });
  page.on('framenavigated', f => { if (f === page.mainFrame()) navigations++; });
  await page.route('**/paymenter/update', async route => {
    const headers = Object.fromEntries(Object.entries(await route.request().allHeaders()).filter(([k]) => !k.startsWith('sec-fetch')));
    await route.fulfill({ response: await route.fetch({ headers }) });
  });
  await page.goto(base + '/login');
  await page.waitForLoadState('networkidle');
  await context.clearCookies();
  await page.fill('#email', 'alice@example.test');
  await page.fill('#password', 'wrong-password');
  await page.click('button[type=submit]');
  await page.waitForTimeout(2500);
  const errorModal = await page.locator('#livewire-error').count();
  console.log(JSON.stringify([{ step: 'expired token', statuses, dialogs, reloads: navigations - 1, errorModal, url: page.url().replace(base, '') }]));
  await browser.close();
})();
