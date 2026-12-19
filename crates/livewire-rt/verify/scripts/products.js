const { chromium } = require('playwright');
const base = process.argv[2];
const out = [];
const norm = s => s.replace(/\s+/g, ' ').trim();
(async () => {
  const browser = await chromium.launch();
  const page = await browser.newPage();
  const errors = [];
  page.on('pageerror', e => errors.push(String(e)));
  const text = async (selector) => norm(await page.locator(selector).first().innerText().catch(() => ''));
  const settle = async () => { await page.waitForLoadState('networkidle'); await page.waitForTimeout(300); };
  const links = async () => (await page.locator('main a[href*="/products/"]').evaluateAll(as => as.map(a => a.getAttribute('href')))).map(h => h.replace(base, ''));
  const record = async (step) => out.push({ step, url: page.url().replace(base, ''), title: await page.title(), main: await text('main'), links: await links() });

  await page.goto(base + '/products/shop'); await settle();
  await record('category');
  await Promise.all([page.waitForURL(u => String(u).endsWith('/products/shop/paid-box'), { timeout: 10000 }), page.click('main a[href$="/products/shop/paid-box"]')]);
  await settle();
  await record('paid product via wire:navigate');
  await page.goto(base + '/products/shop/free-box'); await settle();
  await record('free product');
  const missing = await page.goto(base + '/products/shop/missing');
  out.push({ step: 'missing product', status: missing.status() });
  const hidden = await page.goto(base + '/products/nope');
  out.push({ step: 'missing category', status: hidden.status() });
  out.push({ step: 'page errors', errors });
  await browser.close();
  console.log(JSON.stringify(out, null, 1));
})();
