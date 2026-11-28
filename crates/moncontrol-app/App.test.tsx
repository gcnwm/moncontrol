// Screenshots of the running app on a real desktop, for the design review (DESIGN.md):
//   nsh test --target macos
// Pictures land in .nsh/out/<platform>-<locale>-<scheme>-<width>/<page>.png. Storage starts empty,
// so this is a first launch: the main window shows itself. The run only navigates and scrolls;
// it never presses a setting or maintenance control.
//
// A screenshot that cannot be taken fails the test: a missing picture is not a pass. Platforms
// whose window materials this host cannot draw are skipped with the reason, never faked.
import { expect, open, test } from "nsh/test";
import { platform as hostPlatform } from "os";

type Shot = { platform: "macos" | "windows"; locale: "en-US" | "zh-CN"; scheme: "light" | "dark"; width: number; height: number };

// Each page and a row it must show before its picture is taken (a missing card fails the run).
const pages: [string, string][] = [
  ["dashboard", "id:pixel_shift"],
  ["ai", "id:crosshair"],
  ["gaming", "id:adaptive_sync"],
  ["modes", "id:tab-user"],
  ["input", "id:input-2"],
  ["pip", "id:pip"],
  ["general", "id:power_led"],
  ["preferences", "id:keep-running"],
];
// Pages longer than the window: also taken scrolled to their end.
const long = new Set(["dashboard", "ai", "gaming", "modes", "general", "preferences"]);

const matrix: Shot[] = [];
for (const scheme of ["light", "dark"] as const) {
  for (const locale of ["en-US", "zh-CN"] as const) {
    matrix.push({ platform: "macos", locale, scheme, width: 960, height: 680 });
  }
  matrix.push({ platform: "macos", locale: "en-US", scheme, width: 760, height: 520 });
  matrix.push({ platform: "macos", locale: "zh-CN", scheme, width: 760, height: 520 });
}

async function capture(app: Awaited<ReturnType<typeof open>>, path: string) {
  const png = await app.screenshot(path);
  if (!png || png.length === 0) {
    throw new Error(`no screenshot for ${path}: run with nsh test --target <desktop>`);
  }
}

for (const shot of matrix) {
  const name = `${shot.platform}-${shot.locale}-${shot.scheme}-${shot.width}`;
  const run = hostPlatform() === shot.platform ? test : test.skip;
  run(`pages ${name}`, async () => {
    const app = await open(".", { platform: shot.platform, colorScheme: shot.scheme, locale: shot.locale, width: shot.width, height: shot.height });
    // The main window opens at its default size; take it to the size under test.
    await app.setViewport(shot.width, shot.height);
    await app.waitFor("id:nav-dashboard");
    for (const [page, marker] of pages) {
      await app.press(`id:nav-${page}`);
      await app.waitFor(marker);
      await app.wait(400);
      await capture(app, `.nsh/out/${name}/${page}.png`);
      if (long.has(page)) {
        await app.scroll("id:page-scroll", 4000);
        await capture(app, `.nsh/out/${name}/${page}-end.png`);
      }
    }
    // Overview again, now mounted after the monitor's first read.
    await app.press("id:nav-dashboard");
    await app.waitFor("id:pixel_shift");
    await app.wait(400);
    await capture(app, `.nsh/out/${name}/dashboard-revisit.png`);
    // The component gallery (debug builds) and the tray panel at its real width, at its end.
    await app.press("id:nav-gallery");
    await app.waitFor("text:IconButton");
    await capture(app, `.nsh/out/${name}/gallery.png`);
    await app.scroll("id:page-scroll", 1200);
    await capture(app, `.nsh/out/${name}/gallery-states.png`);
    // Round-2 parts on the gallery's local state (nothing here writes the monitor): a disclosure
    // opened, the color popover open, the tab strip after a press, and a long toast at its
    // widest. Each is captured once its motion settled (reveals are springs of `BASE`; popups
    // `SLOW`), so 800 ms.
    await app.press("role:button[Disclosure (starts collapsed)]");
    await app.waitFor("id:gallery-disclosed-row");
    // The pointer leaves the header so its hover wash is not in the picture.
    await app.hover("id:gallery-disclosed-row");
    await app.wait(800);
    await capture(app, `.nsh/out/${name}/gallery-disclosure-open.png`);
    await app.press("label:/^Crosshair color, #/");
    await app.waitFor("label:Red");
    await app.wait(800);
    await capture(app, `.nsh/out/${name}/gallery-color-popover.png`);
    await app.keyboard.press("escape");
    await app.press("id:tab-rts");
    await app.waitFor("text:/^Selected: RTS/");
    await app.wait(800);
    await capture(app, `.nsh/out/${name}/gallery-tabs.png`);
    await app.press("role:button[Long]");
    await app.waitFor("id:main-toasts >> id:toast");
    await app.wait(800);
    await capture(app, `.nsh/out/${name}/gallery-toast.png`);
    await app.scroll("id:page-scroll", 6000);
    await capture(app, `.nsh/out/${name}/gallery-panel.png`);
    expect(app.texts().length).toBeGreaterThan(0);
  }, 240000);
}

// Windows' Mica, Acrylic and caption buttons need a Windows host: this file only runs them there.
test.skip("pages windows (needs a Windows host: Mica, Acrylic and caption buttons are drawn by Windows)", () => {});
test.skip("pages linux (needs a Linux desktop: GTK chrome and a tray-less session)", () => {});
