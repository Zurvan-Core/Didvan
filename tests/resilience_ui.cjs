const { chromium } = require(process.env.DIDVAN_PLAYWRIGHT || "playwright-core");
const assert = require("node:assert/strict");
(async () => {
  const browser = await chromium.launch({
    executablePath: process.env.DIDVAN_CHROMIUM || "/usr/bin/chromium",
    args: ["--no-sandbox", "--disable-dev-shm-usage"],
  });
  try {
    const page = await browser.newPage({
      viewport: { width: 1360, height: 940 },
    });
    const errors = [];
    page.on("pageerror", (err) => errors.push(err.message));
    page.setDefaultTimeout(25000);
    const base = "http://127.0.0.1:8888";
    const login = await page.request.post(base + "/api/v1/auth/login", {
      data: { username: "labadmin", password: process.env.LAB_PASSWORD },
    });
    assert.equal(login.status(), 200);
    await page.goto(base);
    await page
      .getByText(/Subscription Route Health|سلامت مسیرهای اشتراک/)
      .waitFor();
    console.log("PASS dashboard health with authenticated session");
    await page.goto(base + "/hosts");
    const button = (name) => page.getByRole("button", { name });
    await button(/^Edit$|^ویرایش$/)
      .first()
      .click();
    const field = page.getByPlaceholder(/Frankfurt/);
    await field.fill("test-changed");
    await button(/Save Host|ذخیره هاست/).click();
    await page.getByText(/Losing Last Host|از دست دادن آخرین هاست/).waitFor();
    await button(/Cancel|انصراف/)
      .last()
      .click();
    assert.equal(await field.inputValue(), "test-changed");
    console.log("PASS review cancellation preserves host changes");
    await button(/Save Host|ذخیره هاست/).click();
    await button(/Publish To All|انتشار برای همه/).click();
    await page.getByText("test-changed", { exact: true }).first().waitFor();
    await page.reload();
    await page.getByText("test-changed", { exact: true }).first().waitFor();
    assert.deepEqual(errors, []);
    console.log("PASS publish and reload with no page errors");
  } finally {
    await browser.close();
  }
})().catch((err) => {
  console.error(err.message);
  process.exitCode = 1;
});
