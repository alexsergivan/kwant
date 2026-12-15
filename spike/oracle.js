// Engine-independent observer (JXA, no TCC needed): pointer position, frontmost app,
// and the number of on-screen TextEdit document windows (CGWindowList owner/layer only).
ObjC.import('AppKit');
ObjC.import('CoreGraphics');
function run(argv) {
  const loc = $.NSEvent.mouseLocation;
  const fm = $.NSWorkspace.sharedWorkspace.frontmostApplication;
  const raw = $.CGWindowListCopyWindowInfo(1 | 16, 0); // OnScreenOnly | ExcludeDesktopElements
  const list = ObjC.deepUnwrap(ObjC.castRefToObject(raw)) || [];
  let n = 0;
  for (const w of list) {
    const b = w.kCGWindowBounds || {};
    if (w.kCGWindowOwnerName === 'TextEdit' && w.kCGWindowLayer === 0 && (b.Height || 0) > 80) n++;
  }
  return JSON.stringify({
    mouse: { x: Math.round(loc.x * 10) / 10, y: Math.round(loc.y * 10) / 10 },
    frontmost: fm.localizedName.js,
    frontmost_bundle: fm.bundleIdentifier.js,
    textedit_windows: n,
  });
}
