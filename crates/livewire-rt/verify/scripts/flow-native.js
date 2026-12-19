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
  const update = () => page.waitForResponse(r => r.url().includes('/paymenter/update'), { timeout: 10000 });
  const act = async (selector) => { await Promise.all([update(), page.click(selector)]); await page.waitForTimeout(400); };
  const hidden = async (selector) => { await Promise.all([update(), page.$eval(selector, el => el.click())]); await page.waitForTimeout(400); };
  const record = async (step, extra = {}) => out.push({ step, url: page.url().replace(base, ''), main: await text('main'), nav: await text('nav'), ...extra });

  await page.goto(base + '/login'); await settle();
  await record('login page');
  await page.click('button[type=submit]'); await page.waitForTimeout(800);
  await record('login empty');
  await page.fill('#email', 'alice@example.test'); await page.fill('#password', 'wrong');
  await act('button[type=submit]');
  await record('login wrong password');
  await page.fill('#password', 'secret123');
  await Promise.all([page.waitForURL(u => !String(u).endsWith('/login'), { timeout: 10000 }), page.click('button[type=submit]')]);
  await settle();
  await record('dashboard');

  await hidden('[wire\\:click\\.stop^="markAsRead"]');
  await record('notification marked read');
  await Promise.all([page.waitForURL(u => String(u).endsWith('/invoices'), { timeout: 10000, waitUntil: 'commit' }), page.$$eval('[wire\\:click^="goToNotification"]', els => els[1].click())]);
  await settle();
  await record('notification opened');

  await act('button[wire\\:click=nextPage]');
  await record('invoices next');
  await act('button[wire\\:click="gotoPage(3)"]');
  await record('invoices goto 3');
  await act('button[wire\\:click=previousPage]');
  await record('invoices previous');
  await page.reload(); await settle();
  await record('invoices reload');

  await page.goto(base + '/services'); await settle();
  await record('services');
  await page.goto(base + '/tickets'); await settle();
  await record('tickets');

  await Promise.all([page.waitForURL(u => String(u) === base + '/', { timeout: 10000 }), page.$eval('[wire\\:click=logout]', el => el.click())]);
  await settle();
  await record('logged out');
  await page.goto(base + '/dashboard'); await settle();
  out.push({ step: 'dashboard as guest', url: page.url().replace(base, '') });

  await page.goto(base + '/password/request'); await settle();
  await record('password request page');
  await page.click('button[type=submit]'); await page.waitForTimeout(800);
  await record('password request empty');
  await page.fill('#email', 'not-an-email');
  await page.click('button[type=submit]'); await page.waitForTimeout(800);
  await record('password request invalid');
  await page.fill('#email', 'alice@example.test');
  await act('button[type=submit]');
  await record('password request sent', { body: await text('body') });
  await act('button[type=submit]');
  await record('password request throttled');
  out.push({ step: 'page errors', errors: errors.filter(e => !e.includes('Passkey')) });
  console.log(JSON.stringify(out));
  await browser.close();
})();
