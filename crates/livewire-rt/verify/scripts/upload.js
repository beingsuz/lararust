const { chromium } = require('playwright');

const [base, dir] = process.argv.slice(2);
const files = (names) => names.map((name) => `${dir}/${name}`);

(async () => {
    const browser = await chromium.launch();
    const page = await browser.newPage();
    const steps = [];
    const text = async (selector) => (await page.locator(selector).innerText()).replace(/\s+/g, ' ').trim();
    const record = async (step) => {
        const preview = await page.locator('#preview').count();
        steps.push({
            step,
            pending: await text('#pending'),
            stored: await text('#stored'),
            errors: await text('#errors'),
            preview: preview ? (await page.locator('#preview').evaluate((img) => img.complete && img.naturalWidth)) : null,
            message: await page.locator('#message').inputValue(),
        });
    };
    const idle = async () => {
        await page.waitForLoadState('networkidle');
        await page.waitForTimeout(300);
    };

    await page.goto(`${base}/probe/upload`);
    await idle();
    await record('loaded');

    await page.locator('#attachments').setInputFiles(files(['pixel.png', 'notes.txt']));
    await page.waitForFunction(() => document.querySelectorAll('#pending li').length === 2);
    await idle();
    await record('uploaded two');

    await page.locator('#attachments').setInputFiles(files(['big.log']));
    await page.waitForFunction(() => document.querySelectorAll('#pending li').length === 3);
    await idle();
    await record('uploaded big');

    await page.fill('#message', 'Sent from a browser');
    await page.click('#save');
    await idle();
    await record('save rejected');

    await page.reload();
    await idle();
    await page.locator('#attachments').setInputFiles(files(['pixel.png', 'notes.txt']));
    await page.waitForFunction(() => document.querySelectorAll('#pending li').length === 2);
    await idle();
    await page.fill('#message', 'Sent from a browser');
    await page.click('#save');
    await page.waitForFunction(() => document.querySelectorAll('#stored li').length === 2);
    await idle();
    await record('saved');

    console.log(JSON.stringify(steps, null, 1));
    await browser.close();
})();
