/** @type {import('tailwindcss').Config} */
import { LOW_HEIGHTS } from './src/lowHeights.js';

const SHADES = ['50', '100', '200', '300', '400', '500', '600', '700', '800', '900', '950'];
const ch = (name) => `rgb(var(--kw-${name}) / <alpha-value>)`;
const ramp = (fam) => Object.fromEntries(SHADES.map((n) => [n, ch(`${fam}-${n}`)]));
const tok = (name) => ch(`${name}-rgb`);

/**
 * The low windows an approval card asks for, in one place. Each name is a variant (`low-phone:mb-0`), `low:` is a phone
 * or a wide one, and modern.css takes the same ones with @apply. The order counts: a later one wins, and `sm:` and up
 * win over all of them, so from 640 px a class that has an `sm:` one beside it needs its `!` (`low-wide:!pb-2`).
 */
const PHONE = '(max-width: 639.98px)';
const windows = {
  // A phone with its keyboard open. From 600 px of height the card as it always was has room for a command of four rows.
  'low-phone': { width: PHONE, under: LOW_HEIGHTS.phone },
  // ... too narrow for Deny and "Always allow any command" in one row
  'low-narrow': { width: `${PHONE} and (max-width: 343.98px)`, under: LOW_HEIGHTS.phone },
  // ... with a row to spare for how long "Always allow" lasts
  'low-roomy': { width: PHONE, under: LOW_HEIGHTS.phone, from: LOW_HEIGHTS.short },
  // A phone on its side, a laptop at 200%
  'low-wide': { width: '(min-width: 640px)', under: LOW_HEIGHTS.short },
  // A phone where the box of a long command is cut (modern.css)
  'cut-box': { width: PHONE, under: LOW_HEIGHTS.box },
};
// Each window is asked twice: of the window itself, or of the mark trackAppHeight (pwa.ts) puts on <html> while a keyboard
// covers the page, which iPhones before iOS 27.3 do without making the window smaller. While the mark is there only the mark
// counts, so a window that is "roomy" with 300 px in view is not. :where() adds no weight.
const formats = ({ width, under, from }) => [
  `@media ${width} and (max-height: ${under - 0.02}px)${from ? ` and (min-height: ${from}px)` : ''} { :where(html:not([data-kw-covered])) & }`,
  `@media ${width} { :where(html[data-kw-covered~="${under}"]${from ? `:not([data-kw-covered~="${from}"])` : ''}) & }`,
];

export default {
  content: [
    "./index.html",
    "./src/**/*.{js,ts,jsx,tsx}",
  ],
  theme: {
    extend: {
      // new-look-foundation (PR A): every ramp kwant paints with is a channel var from src/styles/generated/look.css
      // (built from look.json), so [data-theme] on <html> flips the whole app and `/50` opacity keeps working.
      // Dark = Lantern dark (rose, amber and teal stay Tailwind stock); light = the inverted ramp. Names: impl.md §Names.
      colors: {
        zinc: ramp('zinc'),
        sky: ramp('sky'),
        rose: ramp('rose'),
        amber: ramp('amber'),
        teal: ramp('teal'),
        black: ch('black'),
        // "You have the wheel" in a bot's browser (Mira's stage spec §1): never sky-* (violet here), never amber
        control: {
          DEFAULT: tok('control'),
          ink: tok('control-ink'),
          edge: tok('border-control'),
        },
        // Lantern semantic colours (tokens.json > color), per theme.
        canvas: tok('canvas'),
        panel: tok('panel'),
        raised: tok('raised'),
        sunken: tok('sunken'),
        overlay: tok('overlay'),
        ink: tok('ink'),
        ink2: tok('ink2'),
        muted: tok('muted'),
        // The solid soft accent is accent-tint: bg-accent-soft is already the soft gradient (backgroundImage below).
        accent: { DEFAULT: tok('accent'), hover: tok('accent-hover'), tint: tok('accent-soft'), ink: tok('accent-ink') },
        'on-accent': tok('on-accent'),
        // Status colours, one meaning each: ok = healthy/kept, working = busy, warn = needs you, bad = failed, info = neutral news.
        ok: { DEFAULT: tok('ok'), soft: tok('ok-soft') },
        working: { DEFAULT: tok('working'), soft: tok('working-soft') },
        warn: { DEFAULT: tok('warn'), soft: tok('warn-soft') },
        bad: { DEFAULT: tok('bad'), soft: tok('bad-soft') },
        info: tok('info'),
        focus: tok('focus'),
      },
      // Amber words are darker than amber fills in light mode, so they stay readable on an amber tint (the hover of an
      // amber button). Only text-warn changes; bg-, border-, ring- and fill-warn keep the warn colour above.
      textColor: { warn: { DEFAULT: tok('warn-text') } },
      // Layered surfaces, dark to light: rail < side < main < raised < overlay. Use these instead of
      // picking a zinc shade, so depth reads the same everywhere. Backed by CSS variables (look.css).
      backgroundColor: {
        'surface-rail': 'var(--kw-surface-rail)',
        'surface-side': 'var(--kw-surface-side)',
        'surface-main': 'var(--kw-surface-main)',
        'surface-raised': 'var(--kw-surface-raised)',
        'surface-overlay': 'var(--kw-surface-overlay)',
        glass: 'var(--kw-glass)',
        scrim: 'var(--kw-scrim)',
      },
      ringColor: { hairline: 'var(--kw-hairline)', 'hairline-strong': 'var(--kw-hairline-strong)' },
      borderColor: {
        hairline: 'var(--kw-hairline)',
        'hairline-strong': 'var(--kw-hairline-strong)',
      },
      backgroundImage: {
        // The one accent gradient: primary buttons, the active item, the bot-home hero glow
        'accent-gradient': 'linear-gradient(135deg, #745bef 0%, #5b47d6 100%)',
        'accent-soft': 'linear-gradient(135deg, rgb(122 98 240 / 0.22) 0%, rgb(91 71 214 / 0.10) 100%)',
      },
      boxShadow: {
        card: 'var(--kw-sh-card)',
        raised: 'var(--kw-sh-raised)',
        panel: 'var(--kw-sh-panel)',
        float: 'var(--kw-sh-float)',
        glow: '0 0 0 1px rgb(157 143 255 / 0.35), 0 8px 24px -8px rgb(122 98 240 / 0.55)',
      },
      // Softer corners: buttons 8-10px, cards 12px, panels 16px (chips use rounded-full)
      borderRadius: {
        lg: '0.5rem',
        xl: '0.625rem',
        '2xl': '0.75rem',
        '3xl': '1rem',
      },
      // The type scale (new-look D5, look.json > type): five sizes and nothing else. meta 12 · ui 14 · body 16 ·
      // title 20 · display 28, all rem through --kw-fs-*, so Settings › Appearance › Text size scales every one.
      // tests/lookBudget.test.mjs keeps it at five; scripts/calmPass.mjs maps any other size onto these.
      fontSize: {
        meta: ['var(--kw-fs-meta)', { lineHeight: 'var(--kw-lh-meta)' }],
        ui: ['var(--kw-fs-ui)', { lineHeight: 'var(--kw-lh-ui)' }],
        body: ['var(--kw-fs-body)', { lineHeight: 'var(--kw-lh-body)', letterSpacing: 'var(--kw-tr-body)' }],
        title: ['var(--kw-fs-title)', { lineHeight: 'var(--kw-lh-title)', letterSpacing: 'var(--kw-tr-title)' }],
        display: ['var(--kw-fs-display)', { lineHeight: 'var(--kw-lh-display)', letterSpacing: 'var(--kw-tr-display)' }],
      },
      // chat-column-760 (#1816): the one chat column the stream and the floating composer share (look.json > size.chatMax)
      maxWidth: { chat: 'var(--kw-size-chat-max)' },
      fontFamily: {
        sans: ['Inter', '-apple-system', 'BlinkMacSystemFont', '"Segoe UI"', 'Roboto', 'sans-serif'],
        mono: ['"JetBrains Mono"', 'monospace'],
      },
    },
  },
  plugins: [
    ({ addVariant }) => {
      addVariant('low', [...formats(windows['low-phone']), ...formats(windows['low-wide'])]);
      for (const [name, asked] of Object.entries(windows)) addVariant(name, formats(asked));
    },
  ],
}
