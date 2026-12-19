const { chromium } = require('playwright');
const { execFileSync } = require('child_process');
const crypto = require('crypto');
const base = process.argv[2];
const database = process.argv[3];
const out = [];
const norm = s => s.replace(/\s+/g, ' ').trim();
const totp = (secret, offset = 0) => {
  const alphabet = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ234567';
  let bits = '';
  for (const c of secret.replace(/=+$/, '')) bits += alphabet.indexOf(c).toString(2).padStart(5, '0');
  const key = Buffer.from(bits.match(/.{8}/g).map(b => parseInt(b, 2)));
  const counter = Buffer.alloc(8);
  counter.writeBigUInt64BE(BigInt(Math.floor(Date.now() / 30000) + offset));
  const hmac = crypto.createHmac('sha1', key).update(counter).digest();
  const at = hmac[19] & 0xf;
  return String((hmac.readUInt32BE(at) & 0x7fffffff) % 1000000).padStart(6, '0');
};
(async () => {
  const browser = await chromium.launch();
  const page = await browser.newPage();
  const errors = [];
  page.on('pageerror', e => errors.push(String(e)));
  const text = async (selector) => norm(await page.locator(selector).first().innerText().catch(() => ''));
  const settle = async () => { await page.waitForLoadState('networkidle'); await page.waitForTimeout(300); };
  const update = () => page.waitForResponse(r => r.url().includes('/paymenter/update'), { timeout: 10000 });
  const act = async (selector) => { await page.$$eval('form', forms => forms.forEach(f => { f.noValidate = true; })); await Promise.all([update(), page.click(selector)]); await page.waitForTimeout(500); };
  const record = async (step, extra = {}) => out.push({ step, url: page.url().replace(base, ''), main: await text('main'), ...extra });
  const login = async (email) => {
    await page.goto(base + '/login'); await settle();
    await page.fill('#email', email); await page.fill('#password', 'secret123');
    await Promise.all([page.waitForURL(u => !String(u).endsWith('/login'), { timeout: 10000 }), page.click('button[type=submit]')]);
    await settle();
  };
  const logout = async () => {
    await Promise.all([page.waitForURL(u => String(u) === base + '/', { timeout: 10000 }), page.$eval('[wire\\:click=logout]', el => el.click())]);
    await settle();
  };
  const verify = async (code) => {
    await Promise.all([update(), page.evaluate(code => { const c = Livewire.all().find(c => c.name === 'auth.tfa'); c.$wire.set('code', code, false); c.$wire.verify(); }, code)]);
    await page.waitForTimeout(600);
  };
  try {
  await login('alice@example.test');
  await page.goto(base + '/account/security'); await settle();
  await act('[wire\\:click=enableTwoFactor]');
  const secret = (await page.evaluate(() => document.body.innerText.match(/\b[A-Z2-7]{16,}\b/) || []))[0];
  await page.fill('[wire\\:model=twoFactorCode]', totp(secret));
  await act('form[wire\\:submit\\.prevent=enableTwoFactor] button[type=submit]');
  out.push({ step: 'two factor enabled', enabled: (await text('main')).includes(secret) === false });
  await logout();
  await login('alice@example.test');
  await record('two factor step');
  await act('form button[type=submit]');
  await record('two factor empty');
  await verify('abc');
  await record('two factor not numeric');
  const code = totp(secret);
  await verify(code === '000000' ? '111111' : '000000');
  await record('two factor wrong');
  await Promise.all([page.waitForURL(u => String(u).endsWith('/dashboard'), { timeout: 10000 }), verify(code)]);
  await settle();
  await record('two factor signed in');
  await logout();
  await login('alice@example.test');
  await verify(code);
  await record('two factor replayed');

  await page.context().clearCookies();
  await login('carol@example.test');
  await record('verify email page');
  await act('form#verify-email button[type=submit]');
  await record('verify email resent');
  await act('form#verify-email button[type=submit]');
  await record('verify email throttled');
  const body = execFileSync('sqlite3', [database, "select body from email_logs where \"to\" = 'carol@example.test' order by id desc limit 1"]).toString();
  const link = (body.match(/https?:\/\/[^"'\s<>]*email\/verify\/[^"'\s<>]*/) || [''])[0].replace(/&amp;/g, '&');
  out.push({ step: 'verify email link', path: new URL(link || base).pathname });
  await page.goto(base + new URL(link).pathname + new URL(link).search); await settle();
  await record('verify email followed');
  await page.goto(base + '/email/verify'); await settle();
  await record('verify email after');
  } catch (e) {
    out.push({ step: 'failed', error: String(e).split('\n')[0], url: page.url().replace(base, ''), main: await text('main') });
  }
  out.push({ step: 'page errors', errors });
  console.log(JSON.stringify(out, null, 1));
  await browser.close();
})();
