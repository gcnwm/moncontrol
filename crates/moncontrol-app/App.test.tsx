// Screenshots of the running app on a real desktop, for the design review (DESIGN.md):
//   nsh test --target macos
// Pictures land in .nsh/out/<platform>-<locale>-<scheme>-<width>/<page>.png. Storage starts empty,
// so this is a first launch: the main window shows itself. The page matrix only navigates and
// scrolls; it never presses a setting or maintenance control. The write-feedback test (below) does
// press settings, on the in-memory demo monitor only, and runs only with MONCONTROL_DEMO_LATENCY_MS.
//
// A screenshot that cannot be taken fails the test: a missing picture is not a pass. Platforms
// whose window materials this host cannot draw are skipped with the reason, never faked.
import { expect, open, test } from "nsh/test";
import { platform as hostPlatform } from "os";

type Shot = { platform: "macos" | "windows"; locale: "en-US" | "zh-CN"; scheme: "light" | "dark"; width: number; height: number };

// Each page and a row it must show before its picture is taken (a missing card fails the run).
const pages: [string, string][] = [
  ["dashboard", "id:overview-mode"],
  ["ai", "id:crosshair"],
  ["gaming", "id:adaptive_sync"],
  ["modes", "id:tab-user"],
  ["input", "id:input-2"],
  ["pip", "id:pip"],
  ["oled_care", "id:pixel_shift"],
  ["general", "id:power_led"],
  ["preferences", "id:confirm-mode-switch"],
];
// Pages longer than the window: also taken scrolled to their end.
const long = new Set(["ai", "gaming", "modes", "oled_care", "general", "preferences"]);

const matrix: Shot[] = [];
for (const scheme of ["light", "dark"] as const) {
  for (const locale of ["en-US", "zh-CN"] as const) {
    matrix.push({ platform: "macos", locale, scheme, width: 960, height: 680 });
  }
  matrix.push({ platform: "macos", locale: "en-US", scheme, width: 760, height: 520 });
  matrix.push({ platform: "macos", locale: "zh-CN", scheme, width: 760, height: 520 });
  // A wide window: the page stays at most CONTENT_MAX_W wide, centered in the pane.
  matrix.push({ platform: "macos", locale: "en-US", scheme, width: 1440, height: 900 });
}

async function capture(app: Awaited<ReturnType<typeof open>>, path: string) {
  const png = await app.screenshot(path);
  if (!png || png.length === 0) {
    throw new Error(`no screenshot for ${path}: run with nsh test --target <desktop>`);
  }
}

function openShot(shot: Shot) {
  return open(".", { platform: shot.platform, colorScheme: shot.scheme, locale: shot.locale, width: shot.width, height: shot.height, storage: { __moncontrol_ephemeral_profiles: "1" } });
}

// One test per page and configuration, so a change takes only the pictures it touches:
//   nsh test --target macos --filter "page dashboard"                        one page, every configuration
//   nsh test --target macos --filter "page dashboard macos-zh-CN-light-960"  one picture
for (const shot of matrix) {
  const name = `${shot.platform}-${shot.locale}-${shot.scheme}-${shot.width}`;
  const run = hostPlatform() === shot.platform ? test : test.skip;
  for (const [page, marker] of pages) {
    run(`page ${page} ${name}`, async () => {
      const app = await openShot(shot);
      // The main window opens at its default size; take it to the size under test.
      await app.setViewport(shot.width, shot.height);
      await app.waitFor("id:nav-dashboard");
      await app.press(`id:nav-${page}`);
      await app.waitFor(marker);
      await app.wait(400);
      await capture(app, `.nsh/out/${name}/${page}.png`);
      if (long.has(page)) {
        await app.scroll("id:page-scroll", 4000);
        await capture(app, `.nsh/out/${name}/${page}-end.png`);
      }
      if (page === "dashboard") {
        // The dialog that picks its quick controls (preferences only; nothing is written).
        await app.press(shot.locale === "zh-CN" ? "role:button[编辑…]" : "role:button[Edit…]");
        await app.waitFor("id:overview-chosen");
        await app.wait(800);
        await capture(app, `.nsh/out/${name}/dashboard-edit.png`);
      }
    }, 60000);
  }

  run(`gallery ${name}`, async () => {
    const app = await openShot(shot);
    await app.setViewport(shot.width, shot.height);
    await app.waitFor("id:nav-dashboard");
    // A slider's number opened for typing (Escape closes it; nothing is written). Skipped when
    // Brightness is disabled (the HDR demo state).
    await app.press("id:nav-modes");
    const brightness = shot.locale === "zh-CN" ? "label:/^亮度，\\d+，编辑$/" : "label:/^Brightness, \\d+, edit$/";
    await app.waitFor(brightness);
    if (app.enabled(brightness)) {
      await app.press(brightness);
      await app.wait(400);
      await capture(app, `.nsh/out/${name}/value-entry.png`);
      await app.keyboard.press("escape");
    }
    // The component gallery (debug builds) and the tray panel at its real width, at its end.
    await app.press("id:nav-gallery");
    await app.waitFor("text:IconButton");
    await capture(app, `.nsh/out/${name}/gallery.png`);
    await app.scroll("id:page-scroll", 1200);
    await capture(app, `.nsh/out/${name}/gallery-states.png`);
    await app.hover("id:gallery-position-picker");
    await app.wait(800);
    await capture(app, `.nsh/out/${name}/gallery-position-picker.png`);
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
    // Bring the swatch into view and target it after the disclosure has shifted the layout.
    await app.scroll("id:page-scroll", 320);
    const swatch = "label:/^Crosshair color, #/";
    await app.wait(400);
    // The popover closes on any press outside it, as macOS popovers do, and a click in another app
    // while this runs is one. Open it again then; three misses in a row are a real failure.
    let captured = false;
    for (let attempt = 1; attempt <= 3 && !captured; attempt++) {
      await app.press(swatch);
      await app.wait(800);
      if (app.count("label:Red") > 0) {
        await capture(app, `.nsh/out/${name}/gallery-color-popover.png`);
        captured = app.count("label:Red") > 0;
      }
      if (!captured) {
        console.log(`pages ${name}: the color popover closed by itself (attempt ${attempt} of 3)`);
        await app.waitFor("label:Red", { state: "gone" });
      }
    }
    expect(captured).toBe(true);
    // The swatch closes it too, so nothing depends on it staying open until now.
    if (app.count("label:Red") > 0) await app.press(swatch);
    await app.waitFor("label:Red", { state: "gone" });
    await app.waitFor("id:tab-rts");
    await app.press("id:tab-rts");
    await app.waitFor("text:/^Selected: RTS/");
    await app.wait(800);
    await capture(app, `.nsh/out/${name}/gallery-tabs.png`);
    await app.press("role:button[Long]");
    await app.waitFor("id:main-toasts >> id:toast");
    await app.wait(800);
    await capture(app, `.nsh/out/${name}/gallery-toast.png`);
    // A hovered toast holds its timer; at 760 the pointer left by "Long" is over it.
    await app.hover("id:nav-gallery");
    await app.waitFor("id:main-toasts >> id:toast", { state: "gone", timeout: 10000 });
    await app.scroll("id:page-scroll", 6000);
    await capture(app, `.nsh/out/${name}/gallery-panel.png`);
    expect(app.texts().length).toBeGreaterThan(0);
  }, 240000);
}
// The tray-controls arranger with a group, a separator and a space (Preferences), a drag in
// progress, and the gallery's tray panel drawing the same list. The prefs are seeded, so the
// window is asked to open at launch ("keep_running": false); storage is the test's, and the
// drop only reorders it (nothing here touches the monitor). Pictures land in
// .nsh/out/<config>/quick-layout*.png.
const quickPrefs = JSON.stringify({
  keep_running: false,
  quick_controls: ["@group:1", "brightness", "sdr_brightness_mode", "@separator:1", "low_blue_light", "@group:2", "auto_dim", "@spacer:1", "static_screen_detection"],
});
for (const shot of matrix.filter((s) => s.width !== 1440)) {
  const name = `${shot.platform}-${shot.locale}-${shot.scheme}-${shot.width}`;
  const run = hostPlatform() === shot.platform ? test : test.skip;
  run(`quick-layout ${name}`, async () => {
    const app = await open(".", { platform: shot.platform, colorScheme: shot.scheme, locale: shot.locale, width: shot.width, height: shot.height, storage: { prefs_v1: quickPrefs, __moncontrol_ephemeral_profiles: "1" } });
    await app.setViewport(shot.width, shot.height);
    await app.waitFor("id:nav-dashboard");
    await app.press("id:nav-preferences");
    await app.waitFor("id:quick-chosen >> role:adjustable");
    const arranger = app.layout("id:quick-arranger");
    if (!arranger) throw new Error("no arranger");
    await app.scroll("id:page-scroll", arranger.y - 80);
    await app.hover("id:quick-arranger");
    await app.wait(600);
    await capture(app, `.nsh/out/${name}/quick-layout.png`);
    // Mid-drag: Brightness held over the tray pane, its ghost and the insertion line showing.
    // Only some agents can hold a drag (`dragAndHold`); where this one can't, say so.
    let held = false;
    try {
      await app.dragAndHold("id:quick-chosen >> role:adjustable >> nth=1", { x: 40, y: 110 });
      held = true;
    } catch (e) {
      console.log(`quick-layout ${name}: no mid-drag picture, this agent cannot hold a drag (${e})`);
    }
    if (held) {
      await app.wait(300);
      await capture(app, `.nsh/out/${name}/quick-layout-drag.png`);
      await app.drop();
    }
    await app.press("id:nav-gallery");
    await app.waitFor("text:IconButton");
    await app.scroll("id:page-scroll", 8000);
    await app.wait(600);
    await capture(app, `.nsh/out/${name}/quick-layout-tray.png`);
  }, 240000);
}

// The pages of a read-only short-command model (#114, #115), on its made-up demo monitor:
//   MONCONTROL_DEMO_SNAPSHOT=<model key, e.g. mpg271qrx_qd_oled> nsh test --target macos --filter short-model
// Any other demo monitor has no Navi Key card, so the test says so and stops.
for (const shot of matrix.filter((s) => s.width !== 1440)) {
  const name = `${shot.platform}-${shot.locale}-${shot.scheme}-${shot.width}`;
  const run = hostPlatform() === shot.platform ? test : test.skip;
  run(`short-model ${name}`, async () => {
    const app = await open(".", { platform: shot.platform, colorScheme: shot.scheme, locale: shot.locale, width: shot.width, height: shot.height, storage: { __moncontrol_ephemeral_profiles: "1" } });
    await app.setViewport(shot.width, shot.height);
    await app.waitFor("id:nav-general");
    await app.press("id:nav-general");
    await app.waitFor("id:osd_timeout");
    if (app.count("id:navi_key_up") === 0) {
      console.log("short-model: not a short-command demo monitor (set MONCONTROL_DEMO_SNAPSHOT=mpg271qrx_qd_oled)");
      return;
    }
    let reportsHdr = false;
    for (const page of ["dashboard", "ai", "gaming", "modes", "input", "pip", "oled_care", "general"]) {
      await app.press(`id:nav-${page}`);
      await app.wait(400);
      if (page === "gaming") reportsHdr = app.count("id:hdr") > 0;
      await capture(app, `.nsh/out/short-${name}/${page}.png`);
      if (long.has(page)) {
        await app.scroll("id:page-scroll", 4000);
        await capture(app, `.nsh/out/short-${name}/${page}-end.png`);
      }
    }
    // Models that don't report HDR are never offered experimental writes.
    await app.press("id:nav-preferences");
    await app.waitFor("id:diagnostic-report");
    const offered = app.count("id:experimental-writes") > 0;
    if (offered !== reportsHdr) throw new Error(`experimental writes offered: ${offered}, HDR reported: ${reportsHdr}`);
    if (!offered) return;
    // Experimental writes: the switch, then the two controls it opens. In memory only.
    await app.press("id:nav-preferences");
    await app.waitFor("id:experimental-writes");
    // The warning is the system's own dialog, so no picture shows it.
    app.onDialog(() => (shot.locale === "zh-CN" ? "打开" : "Turn on"));
    await app.press("id:experimental-writes >> role:switch");
    await app.wait(400);
    await app.scroll("id:page-scroll", 4000);
    await app.wait(300);
    await capture(app, `.nsh/out/short-${name}/experimental-on.png`);
    await app.press("id:nav-modes");
    await app.waitFor("id:brightness >> role:adjustable");
    await app.wait(400);
    await capture(app, `.nsh/out/short-${name}/modes-experimental.png`);
  }, 120000);
}

// The README's pictures, before their frame. `scripts/readme-screenshots.sh` runs these on the demo
// monitor and frames them. The usage record and the saved modes are examples: a first launch has none.
const readmeModel = "mpg322ur_qd_oled_x24";
const readmeStorage = {
  usage_v1: JSON.stringify({ [readmeModel]: { total_seconds: 1382 * 3600, since_clean_seconds: 9 * 3600 + 25 * 60, last_clean_unix_ms: Date.now() - 26 * 3600 * 1000 } }),
  mode_profiles_v1: JSON.stringify(
    ["eco", "user", "premium_color", "fps", "racing", "rts", "rpg", "black_white", "srgb", "adobe_rgb", "display_p3"].map((mode) => ({
      profile: { model: readmeModel, mode, data: { cmds: { "Image.Brightness": [70, true, true] }, nums: {} } },
      source: "monitor",
    })),
  ),
  __moncontrol_ephemeral_profiles: "1",
};
for (const shot of matrix.filter((s) => s.width === 960)) {
  const name = `${shot.locale}-${shot.scheme}`;
  const run = hostPlatform() === shot.platform ? test : test.skip;
  const launch = async (storage: Record<string, string>) => {
    const app = await open(".", { platform: shot.platform, colorScheme: shot.scheme, locale: shot.locale, width: shot.width, height: shot.height, storage });
    await app.setViewport(shot.width, shot.height);
    await app.waitFor("id:nav-dashboard");
    return app;
  };
  run(`readme ${name}`, async () => {
    const app = await launch({ ...readmeStorage, __moncontrol_hide_gallery: "1" });
    // Only Overview is shown in both schemes.
    const shown = pages.filter(([page]) => page === "dashboard" || (shot.scheme === "light" && ["ai", "gaming", "modes"].includes(page)));
    for (const [page, marker] of shown) {
      await app.press(`id:nav-${page}`);
      await app.waitFor(marker);
      await app.wait(600);
      await capture(app, `.nsh/out/readme/${name}-${page}.png`);
    }
  }, 60000);
  if (shot.scheme === "dark") continue;
  // The gallery draws the tray panel at its real size; the script cuts it out.
  run(`readme tray ${name}`, async () => {
    const app = await launch(readmeStorage);
    await app.press("id:nav-gallery");
    await app.waitFor("text:IconButton");
    await app.scroll("id:page-scroll", 8000);
    await app.hover("id:nav-gallery");
    await app.wait(600);
    await capture(app, `.nsh/out/readme/${name}-gallery.png`);
    const at = app.layout("id:gallery-tray-panel");
    if (!at) throw new Error("no tray panel");
    console.log(`readme-tray ${name} ${at.x} ${at.y} ${at.width} ${at.height}`);
  }, 60000);
}

test.skip("pages windows (needs a Windows host: Mica, Acrylic and caption buttons are drawn by Windows)", () => {});
test.skip("pages linux (needs a Linux desktop: GTK chrome and a tray-less session)", () => {});

// Write feedback (DESIGN.md, "States"): presses a switch (General) and a slider (Modes) on the demo
// monitor and captures mid-write, after the write, and after a failure. The test runtime cannot read
// the environment, so the app says what it runs against: the debug component gallery shows
// "Demo monitor: calls take N ms[, writes fail]" only when MONCONTROL_DEMO_SNAPSHOT is set with
// MONCONTROL_DEMO_LATENCY_MS and/or MONCONTROL_DEMO_FAIL_WRITES. Without that line the test presses
// nothing and ends at once (real hardware is never written).
//   MONCONTROL_DEMO_SNAPSHOT=<repo>/research/snapshots/x24-presence-all-restored \
//   MONCONTROL_DEMO_LATENCY_MS=3000 [MONCONTROL_DEMO_FAIL_WRITES=1] nsh test --target macos --filter write-feedback
// Pictures land in .nsh/out/write-feedback-<ok|failed>-<scheme>/ (create the folders first).
for (const scheme of ["light", "dark"] as const) {
  const run = hostPlatform() === "macos" ? test : test.skip;
  run(`write-feedback ${scheme} (needs the demo monitor with latency; ends at once without it)`, async () => {
    const app = await open(".", { platform: "macos", colorScheme: scheme, locale: "en-US", width: 960, height: 680, storage: { __moncontrol_ephemeral_profiles: "1" } });
    await app.setViewport(960, 680);
    await app.waitFor("id:nav-dashboard");
    await app.press("id:nav-gallery");
    await app.waitFor("text:IconButton");
    if (!app.shows("id:demo-write-feedback")) {
      console.log("write-feedback: not a demo monitor with latency (set MONCONTROL_DEMO_SNAPSHOT and MONCONTROL_DEMO_LATENCY_MS); nothing pressed");
      return;
    }
    const note = app.texts().find((t) => t.startsWith("Demo monitor:")) ?? "";
    const latency = Number(/(\d+) ms/.exec(note)?.[1] ?? 0);
    const name = `write-feedback-${note.includes("writes fail") ? "failed" : "ok"}-${scheme}`;
    const shoot = (file: string) => capture(app, `.nsh/out/${name}/${file}.png`);
    const settle = latency + 600;
    // The switch: General's LED.
    await app.press("id:nav-general");
    await app.waitFor("id:power_led >> role:switch");
    await app.hover("id:page-scroll");
    await app.wait(400);
    await shoot("switch-0-idle");
    await app.press("id:power_led >> role:switch");
    await app.wait(400);
    await shoot("switch-1-writing-400ms");
    await app.wait(settle);
    await shoot("switch-2-after");
    await app.wait(1500);
    await shoot("switch-3-after-1500ms");
    // The slider: Modes' brightness.
    await app.press("id:nav-modes");
    await app.waitFor("id:brightness >> role:adjustable");
    await app.hover("id:page-scroll");
    await app.wait(400);
    await shoot("slider-0-idle");
    await app.press("id:brightness >> role:adjustable", { position: { x: 40, y: 8 } });
    await app.wait(400);
    await shoot("slider-1-writing-400ms");
    await app.wait(settle);
    await shoot("slider-2-after");
    await app.wait(1500);
    await shoot("slider-3-after-1500ms");
  }, 240000);
}

// Windows' Mica, Acrylic and caption buttons need a Windows host: this file only runs them there.

// Preferences' diagnostic report over the page: its text once the demo monitor was read, then the
// note after a copy. The demo monitor answers the probe at once.
for (const shot of matrix.filter((s) => s.width !== 1440)) {
  const name = `${shot.platform}-${shot.locale}-${shot.scheme}-${shot.width}`;
  const run = hostPlatform() === shot.platform ? test : test.skip;
  run(`diagnostic report ${name}`, async () => {
    const app = await open(".", { platform: shot.platform, colorScheme: shot.scheme, locale: shot.locale, width: shot.width, height: shot.height, storage: { __moncontrol_ephemeral_profiles: "1" } });
    await app.setViewport(shot.width, shot.height);
    await app.waitFor("id:nav-preferences");
    await app.press("id:nav-preferences");
    await app.waitFor("id:diagnostic-report");
    await app.press("id:diagnostic-report");
    await app.waitFor("id:diagnostic-text");
    await app.wait(800);
    await capture(app, `.nsh/out/${name}/diagnostic-report.png`);
    await app.press(shot.locale === "zh-CN" ? "role:button[复制]" : "role:button[Copy]");
    await app.waitFor(shot.locale === "zh-CN" ? "text:已复制" : "text:Copied");
    await app.wait(400);
    await capture(app, `.nsh/out/${name}/diagnostic-report-copied.png`);
    await app.keyboard.press("escape");
    await app.waitFor("id:diagnostic-text", { state: "gone" });
    await app.scroll("id:page-scroll", 4000);
    await app.wait(400);
    await capture(app, `.nsh/out/${name}/preferences-diagnostics.png`);
  }, 60000);
}
