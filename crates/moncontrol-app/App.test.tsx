// Screenshots of the running app on a desktop target, light and dark:
//   nsh test --target macos
// Pictures land in .nsh/out/. Storage starts empty, so this is a first launch: the main
// window shows itself (it is otherwise hidden until the tray opens it), in English.
import { expect, open, test } from "nsh/test";

for (const colorScheme of ["light", "dark"] as const) {
  test(`pages (${colorScheme})`, async () => {
    const app = await open(".", { platform: "macos", colorScheme, locale: "en-US", width: 960, height: 680 });
    await app.waitFor("label:Components");
    const shoot = async (name: string) => {
      try {
        await app.screenshot(`.nsh/out/${name}-${colorScheme}.png`);
      } catch {
        // Headless: nothing draws the window.
      }
    };
    await app.waitFor("text:Total use");
    await shoot("dashboard");
    await app.press("label:Monitor settings");
    await app.waitFor("label:Image");
    await shoot("settings");
    await app.press("label:Modes & import");
    await app.waitFor("text:Import Gaming Intelligence profiles…");
    await shoot("modes");
    await app.press("label:Preferences");
    await app.waitFor("text:Quick controls");
    await shoot("preferences");
    await app.press("label:Components");
    await app.waitFor("text:IconButton");
    await shoot("gallery");
    // Navigation only: inspect the lower gallery without changing any device setting.
    await app.scroll("id:page-scroll", 500);
    await shoot("gallery-states");
    await app.scroll("id:page-scroll", 2000);
    await shoot("gallery-panel");
    expect(app.texts()).toContain("Monitor settings");
  });
}
