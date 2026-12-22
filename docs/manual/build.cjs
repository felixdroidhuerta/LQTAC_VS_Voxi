// Crea assets/manual-local.pdf a partir de docs/manual/manual.html. Necesita Playwright con Chromium.
const { chromium } = require('playwright');
const path = require('path');
const { pathToFileURL } = require('url');
(async () => {
  const browser = await chromium.launch();
  const page = await browser.newPage();
  await page.goto(pathToFileURL(path.join(__dirname, 'manual.html')).href);
  await page.pdf({
    path: path.join(__dirname, '..', '..', 'assets', 'manual-local.pdf'), preferCSSPageSize: true, printBackground: true, displayHeaderFooter: true, outline: true, tagged: true,
    headerTemplate: '<span></span>',
    footerTemplate: '<div style="width:100%;font-size:8px;color:#8a7fa8;text-align:center">VS Voxi 2.0 · <span class="pageNumber"></span></div>'
  });
  await browser.close();
})();
