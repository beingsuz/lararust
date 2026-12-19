const { chromium } = require('playwright');
const fs = require('fs');
const os = require('os');
const path = require('path');
const files = fs.mkdtempSync(path.join(os.tmpdir(), 'lw-client-'));
fs.writeFileSync(path.join(files, 'notes.txt'), 'hello from the browser\n');
fs.writeFileSync(path.join(files, 'pixel.png'), Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==', 'base64'));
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
  const record = async (step, extra = {}) => out.push({ step, url: strip(page.url()), main: (await text('main')).replace(/\b\d+ seconds? ago\b/g, 'seconds ago'), ...extra });

  try {
  await page.goto(base + '/'); await settle();
  await record('home as guest');
  await page.goto(base + '/login'); await settle();
  await page.fill('#email', 'alice@example.test'); await page.fill('#password', 'secret123');
  await Promise.all([page.waitForURL(u => !String(u).endsWith('/login'), { timeout: 10000 }), page.click('button[type=submit]')]);
  await settle();

  await record('dashboard widgets');
  await Promise.all([page.waitForURL(u => /\/tickets\/\d+$/.test(String(u)), { timeout: 10000 }), page.click('main a[href*="/tickets/"]:not([href$="/create"])')]);
  await settle();
  await record('ticket widget link');
  await page.goto(base + '/'); await settle();
  await record('home signed in');
  for (const status of ['active', 'cancelled', 'bogus']) {
    await page.goto(base + '/services?status=' + status); await settle();
    await record('services ' + status);
  }
  await page.goto(base + '/tickets'); await settle();
  await Promise.all([page.waitForURL(u => /\/tickets\/\d+$/.test(String(u)), { timeout: 10000 }), page.click('main a[href*="/tickets/"]:not([href$="/create"])')]);
  await settle();
  await record('tickets list link');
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


  await page.goto(base + '/tickets/7'); await settle();
  await record('ticket page', { editor: await page.locator('.EasyMDEContainer').count() });
  await act('form[wire\\:submit\\.prevent=save] button[type=submit]');
  await record('ticket reply empty');
  await page.click('.CodeMirror'); await page.keyboard.type('Reply with **bold** text');
  await Promise.all([update(), page.setInputFiles('#attachments', [path.join(files, 'notes.txt'), path.join(files, 'pixel.png')])]);
  await page.waitForTimeout(800);
  await act('form[wire\\:submit\\.prevent=save] button[type=submit]');
  await record('ticket replied', { editor: await page.locator('.CodeMirror').innerText() });
  await page.click('form[wire\\:submit\\.prevent=save] button:has-text("Close Ticket")');
  await page.waitForTimeout(400);
  await record('ticket close asked', { dialog: await text('[x-show="$store.confirmation.show"]') });
  await Promise.all([update(), page.click('[x-show="$store.confirmation.show"] button[x-on\\:click="$store.confirmation.execute()"]')]);
  await page.waitForTimeout(600);
  await record('ticket closed');

  await page.goto(base + '/tickets/create'); await settle();
  await record('ticket create page');
  await act('form[wire\\:submit\\.prevent=create] button[type=submit]');
  await record('ticket create empty');
  await page.fill('#subject', 'New problem');
  await page.selectOption('#department', 'Support');
  await page.selectOption('#priority', 'high');
  await page.$eval('#service', el => { el.insertAdjacentHTML('beforeend', '<option value="1">foreign</option>'); });
  await page.selectOption('#service', '1');
  await page.click('.CodeMirror'); await page.keyboard.type('Created from the browser');
  await act('form[wire\\:submit\\.prevent=create] button[type=submit]');
  await record('ticket create foreign service');
  await page.selectOption('#service', { index: 1 });
  await Promise.all([update(), page.setInputFiles('#attachments', [path.join(files, 'notes.txt')])]);
  await page.waitForTimeout(800);
  await page.$$eval('form', forms => forms.forEach(f => { f.noValidate = true; }));
  await Promise.all([page.waitForURL(u => /\/tickets\/\d+$/.test(String(u)), { timeout: 10000 }), page.click('form[wire\\:submit\\.prevent=create] button[type=submit]')]);
  await settle();
  await record('ticket created');

  await page.goto(base + '/dashboard'); await settle();
  await Promise.all([page.waitForURL(u => /\/services\/\d+$/.test(String(u)), { timeout: 10000 }), page.click('main a[href*="/services/"]')]);
  await settle();
  await record('service widget link');
  await act('button[wire\\:click="$set(\'showCancel\', true)"]');
  await record('service cancel form', { type: await page.inputValue('#type') });
  page.once('dialog', dialog => dialog.dismiss());
  await page.click('[wire\\:click=cancelService]'); await page.waitForTimeout(800);
  await record('service cancel dismissed');
  page.once('dialog', dialog => dialog.accept());
  await act('[wire\\:click=cancelService]');
  await record('service cancel without reason');
  await page.selectOption('#type', 'immediate'); await page.waitForTimeout(300);
  await record('service cancel immediate warning');
  await page.fill('#reason', 'Moving elsewhere');
  page.once('dialog', dialog => dialog.accept());
  await Promise.all([page.waitForURL(u => /\/services\/\d+$/.test(String(u)), { timeout: 10000 }), page.click('[wire\\:click=cancelService]')]);
  await settle();
  await record('service cancelled');
  } catch (e) {
    out.push({ step: 'failed', error: String(e).split('\n')[0], url: strip(page.url()), main: await text('main') });
  }
  out.push({ step: 'page errors', errors });
  console.log(JSON.stringify(out, null, 1));
  await browser.close();
})();
