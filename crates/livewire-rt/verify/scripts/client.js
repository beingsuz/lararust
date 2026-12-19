const { chromium } = require('playwright');
const base = process.argv[2];
const out = [];
const norm = s => s.replace(/\s+/g, ' ').trim();
const strip = s => s.split(base).join('').split(encodeURIComponent(base)).join('');
(async () => {
  const browser = await chromium.launch();
  const context = await browser.newContext();
  await context.route(/paypal\.com/, route => route.fulfill({ status: 200, contentType: 'text/html', body: '<p>gateway</p>' }));
  const page = await context.newPage();
  const errors = [];
  page.on('pageerror', e => errors.push(String(e)));
  const text = async (selector) => norm(await page.locator(selector).first().innerText().catch(() => ''));
  const settle = async () => { await page.waitForLoadState('networkidle'); await page.waitForTimeout(300); };
  const update = () => page.waitForResponse(r => r.url().includes('/paymenter/update'), { timeout: 10000 });
  const act = async (selector) => { await page.$$eval('form', forms => forms.forEach(f => { f.noValidate = true; })); await Promise.all([update(), page.click(selector)]); await page.waitForTimeout(500); };
  const type = async (selector, value) => { await Promise.all([update(), page.fill(selector, value)]); await page.waitForTimeout(500); };
  const record = async (step, extra = {}) => out.push({ step, url: strip(page.url()), main: await text('main'), ...extra });

  try {
  await page.goto(base + '/login'); await settle();
  await page.fill('#email', 'alice@example.test'); await page.fill('#password', 'secret123');
  await Promise.all([page.waitForURL(u => !String(u).endsWith('/login'), { timeout: 10000 }), page.click('button[type=submit]')]);
  await settle();

  await page.goto(base + '/account/credits'); await settle();
  await record('credits page', { amount: await page.inputValue('#amount'), gateway: await page.inputValue('#gateway') });
  await type('#amount', '');
  await act('form[wire\\:submit\\.prevent=addCredit] button[type=submit]');
  await record('credits empty amount');
  await type('#amount', '2');
  await act('form[wire\\:submit\\.prevent=addCredit] button[type=submit]');
  await record('credits below minimum');
  await type('#amount', '500');
  await act('form[wire\\:submit\\.prevent=addCredit] button[type=submit]');
  await record('credits above maximum');
  await type('#amount', '20');
  await act('form[wire\\:submit\\.prevent=addCredit] button[type=submit]');
  await record('credits over the credit limit');
  await type('#amount', '5');
  await page.$$eval('form', forms => forms.forEach(f => { f.noValidate = true; }));
  await Promise.all([page.waitForURL(u => String(u).includes('paypal.com'), { timeout: 10000 }), page.click('form[wire\\:submit\\.prevent=addCredit] button[type=submit]')]);
  out.push({ step: 'credits gateway redirect', url: strip(page.url()) });

  } catch (e) {
    out.push({ step: 'failed', error: String(e).split('\n')[0], url: strip(page.url()), main: await text('main') });
  }
  out.push({ step: 'page errors', errors });
  console.log(JSON.stringify(out, null, 1));
  await browser.close();
})();
