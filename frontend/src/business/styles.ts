// Website styles WebBuilder can be handed. Otto picks one from what the business is and says
// (pickStyle), and the person can change it. Tokens and rules adapted from the MIT-licensed
// ui-ux-pro-max styles catalogue (github.com/nextlevelbuilder/ui-ux-pro-max-skill, © Next Level Builder).

export interface WebStyle {
  id: string;
  name: string;
  /** Words in a brief that point to this style (any language we ship: it, en, de). */
  fits: string[];
  /** Words that rule it out. */
  avoid: string[];
  tokens: string;
  rules: string[];
}

export const WEB_STYLES: WebStyle[] = [
  { id: 'swiss', name: 'Swiss minimal', fits: ['studio', 'architett', 'architect', 'consulen', 'consult', 'berat', 'saas', 'software', 'agenzia', 'agency', 'agentur', 'professional', 'minimal'],
    avoid: ['bambin', 'kids', 'kinder', 'party', 'festa'],
    tokens: '--radius:0; --shadow:none; --gap:2rem; black #000 on white #fff, one accent; neutral #F5F1E8',
    rules: ['12-column grid, max-width 1200px, generous white space', 'Type does the work: 2 weights of one grotesk sans, strong size steps', 'No decoration, no gradients; hover 200ms only'] },
  { id: 'neubrutal', name: 'Neubrutalism', fits: ['startup', 'app', 'gen z', 'giovani', 'creator', 'tech', 'newsletter', 'podcast', 'merch', 'streetwear'],
    avoid: ['lusso', 'luxury', 'luxus', 'banca', 'bank', 'medic', 'arzt', 'legal', 'avvocat', 'anwalt'],
    tokens: '--border:3px solid #000; --shadow:5px 5px 0 #000; --radius:0; #FFDB58 #FF6B6B #4ECDC4 on #FFFDF5',
    rules: ['Hard black borders and offset shadows on every card and button', 'Flat saturated colours, no blur and no gradients', 'Bold sans at 700-900; buttons move 2px on press'] },
  { id: 'glass', name: 'Glassmorphism', fits: ['fintech', 'crypto', 'saas', 'dashboard', 'tech', 'lifestyle', 'premium', 'ai'],
    avoid: ['accessib', 'barrierefrei', 'anzian', 'senior'],
    tokens: '--glass: white at 15% opacity; --blur:15px; --edge: 1px solid white at 20% opacity; vivid gradient background',
    rules: ['Panels of frosted glass over a vivid gradient or photo', 'Check text contrast on the busiest part of the background (4.5:1)', 'Use glass for 2-3 layers at most; content stays on solid cards'] },
  { id: 'clay', name: 'Claymorphism (cartoon)', fits: ['bambin', 'kids', 'kinder', 'scuola', 'school', 'schule', 'gioc', 'game', 'spiel', 'pet', 'animal', 'tier', 'cartoon', 'cartoon', 'fumett', 'educa'],
    avoid: ['banca', 'bank', 'legal', 'avvocat', 'anwalt', 'medic'],
    tokens: '--radius:24px; --shadow:inset -2px -2px 8px rgba(0,0,0,.12), 6px 6px 14px rgba(0,0,0,.12); pastels #FDBCB4 #ADD8E6 #98FF98 #E6E6FA',
    rules: ['Puffy rounded shapes with inner and outer soft shadows', 'Rounded friendly display font (e.g. Nunito, Baloo) for headings', 'Soft bounce on hover: cubic-bezier(.34,1.56,.64,1), 200ms'] },
  { id: 'bento', name: 'Bento grid', fits: ['prodott', 'product', 'produkt', 'app', 'portfolio', 'feature', 'saas', 'gadget', 'device'],
    avoid: ['blog', 'news', 'giornal'],
    tokens: '--card-radius:24px; --gap:16px; --page:#F5F5F7; --card:#fff; --shadow:0 4px 6px rgba(0,0,0,.05)',
    rules: ['Features as tiles of mixed sizes in a 4-column grid (4→2→1 on smaller screens)', 'One idea per tile: a number, a short line, or one visual', 'Hover scale 1.02; the hero tile spans 2×2'] },
  { id: 'editorial', name: 'Editorial magazine', fits: ['blog', 'rivista', 'magazine', 'zeitschrift', 'news', 'giornal', 'scritt', 'writer', 'autor', 'libr', 'book', 'buch', 'cultura', 'kultur'],
    avoid: ['dashboard', 'app'],
    tokens: '--body:Merriweather or Georgia; --head:bold sans; --dropcap:4em; asymmetric grid; black/white + one accent',
    rules: ['Asymmetric columns, big images with captions', 'Drop caps and pull quotes; serif body at 18-20px', 'Reading width 65 characters; sections separated by rules, not boxes'] },
  { id: 'organic', name: 'Organic natural', fits: ['bio', 'organic', 'natur', 'giardin', 'garden', 'garten', 'yoga', 'benessere', 'wellness', 'spa', 'erbor', 'vegan', 'agritur', 'farm', 'hof', 'fiori', 'flower', 'blumen'],
    avoid: ['crypto', 'gaming', 'cyber'],
    tokens: 'forest #228B22, earth #8B4513, sky #87CEEB, beige #F5F5DC; --radius:organic blobs 30-60%',
    rules: ['Soft blob shapes and natural textures (paper, leaves), real photos', 'Earthy palette; no pure black, text in deep green-brown', 'Calm slow motion only (600ms fades)'] },
  { id: 'retrofuture', name: 'Retro-futurism', fits: ['synth', 'music', 'musica', 'musik', 'dj', 'event', 'club', 'arcade', 'vinyl', 'vinil'],
    avoid: ['medic', 'legal', 'bank'],
    tokens: 'neon magenta #FF2BD6, cyan #00F0FF on deep navy #0B0B2B; chrome gradients; grid horizon',
    rules: ['80s sunset gradients, perspective grid floor, chrome headings', 'Glow only on key elements; keep body text plain and readable', 'Respect prefers-reduced-motion for any scanline or flicker'] },
  { id: 'y2k', name: 'Y2K', fits: ['moda', 'fashion', 'mode', 'beauty', 'cosmet', 'nail', 'unghie', 'gen z', 'vintage 2000', 'boutique'],
    avoid: ['legal', 'bank', 'medic'],
    tokens: 'iridescent pink #FF6EC7, baby blue #A0E7FF, silver chrome; --radius:999px pills; bubbly stars',
    rules: ['Glossy, iridescent and pill-shaped; sparkles and stars as accents', 'Playful display type, but body in a clean sans', 'Keep the product photos clean; decoration around them, never over them'] },
  { id: 'memphis', name: 'Memphis playful', fits: ['party', 'festa', 'evento', 'gelat', 'ice cream', 'eis', 'caffè', 'cafe', 'bar', 'creativ', 'kreativ', 'kids', 'toy', 'giocattol'],
    avoid: ['lusso', 'luxury', 'legal', 'medic'],
    tokens: 'primary-bright #FF6F61 #FFD23F #3BCEAC #6A4C93 on cream; squiggles, dots, zigzags',
    rules: ['Geometric confetti shapes in the background, never behind text', 'Thick outlines and flat bright fills', 'Big friendly headings; one shape family repeated for rhythm'] },
  { id: 'luxedark', name: 'Luxury dark', fits: ['lusso', 'luxury', 'luxus', 'gioiell', 'jewel', 'schmuck', 'orolog', 'watch', 'uhr', 'vino', 'wine', 'wein', 'ristorante', 'restaurant', 'hotel', 'fine dining', 'sartori', 'tailor'],
    avoid: ['kids', 'bambin', 'discount', 'sconto'],
    tokens: 'near-black #0A0A0A, warm ivory #F2EDE4, gold #C8A96A used sparingly; serif display (Cormorant, Playfair)',
    rules: ['Lots of dark space, few words, large photography', 'Thin serif display, letter-spaced small caps for labels', 'Slow fades (600-800ms), no bounce, no bright colours'] },
  { id: 'aurora', name: 'Aurora gradient', fits: ['ai', 'saas', 'startup', 'tech', 'app', 'innovat', 'launch', 'lancio'],
    avoid: ['legal', 'heritage', 'tradizion'],
    tokens: 'mesh gradient of #7F5AF0 #2CB67D #00C2FF on #0F0E17 or white; --blur:80px blobs',
    rules: ['Soft moving colour fields behind the hero only', 'Content on solid surfaces; gradient never under body text', 'Animate the gradient slowly (20s+) and stop it for reduced motion'] },
  { id: 'brutal', name: 'Raw brutalism', fits: ['art', 'arte', 'kunst', 'galler', 'portfolio', 'designer', 'fotograf', 'photograph', 'zine', 'underground'],
    avoid: ['bank', 'medic', 'kids', 'bambin'],
    tokens: 'system fonts, #000 on #fff or raw colour blocks; visible grid lines; no radius, no shadow',
    rules: ['Default-looking elements used on purpose, big type, raw borders', 'Strong hierarchy so it still reads clearly', 'Links are obvious: underlined, high contrast'] },
  { id: 'bigminimal', name: 'Exaggerated minimal', fits: ['brand', 'lancio', 'launch', 'single product', 'prodotto unico', 'statement', 'agency', 'agenzia', 'architett'],
    avoid: ['catalog', 'catalogo', 'shop molti'],
    tokens: 'hero type 12-18vw, one colour + white; --gap:6rem; no images or one',
    rules: ['A single huge statement per screen', 'Extreme scale contrast between headline and body', 'Scroll reveals one idea at a time'] },
  { id: 'kinetic', name: 'Kinetic type', fits: ['music', 'musica', 'evento', 'event', 'festival', 'sport', 'fitness', 'palestra', 'gym', 'brand'],
    avoid: ['accessib', 'senior', 'anzian'],
    tokens: 'variable fonts; bold condensed display; 2 colours; motion 300-600ms',
    rules: ['Headlines that move on scroll or hover (variable weight, marquee)', 'Body text never moves', 'Everything static with prefers-reduced-motion'] },
  { id: 'vintage', name: 'Vintage analog', fits: ['forno', 'bakery', 'bäckerei', 'pane', 'barbier', 'barber', 'artigian', 'craft', 'handwerk', 'birra', 'beer', 'bier', 'trattoria', 'osteria', 'pizzer', 'tradizion', 'heritage'],
    avoid: ['saas', 'crypto', 'ai'],
    tokens: 'warm paper #F4ECD8, ink #2B2B2B, rust #B5552B; grain texture 3-5%; slab or old-style serif',
    rules: ['Film grain and paper textures, badges and stamps', 'Warm, slightly faded photos', 'Hand-drawn or engraved icons, never mixed with flat UI icons'] },
  { id: 'flat', name: 'Flat friendly', fits: ['servizi', 'service', 'dienst', 'idraul', 'plumb', 'elettric', 'electric', 'pulizi', 'clean', 'reinig', 'trasloc', 'moving', 'local', 'locale'],
    avoid: [],
    tokens: '--radius:8px; flat colour blocks; brand primary + white; no shadows or 1 subtle',
    rules: ['Big clear buttons: call, WhatsApp, book', 'Simple flat icons for each service', 'Fast and plain: perfect on old phones'] },
  { id: 'trust', name: 'Trust & authority', fits: ['avvocat', 'lawyer', 'anwalt', 'commercial', 'accountant', 'steuer', 'medic', 'doctor', 'arzt', 'dentist', 'clinic', 'clinica', 'assicura', 'insurance', 'versicher', 'immobil', 'real estate', 'finanz'],
    avoid: ['party', 'gaming'],
    tokens: 'navy #1E3A5F, white, one calm accent #2E7D6B; serif headings, sans body; --radius:6px',
    rules: ['Credentials, reviews and real faces above the fold', 'Calm layout, plenty of space, no gimmicks', 'Clear contact and address everywhere; legal pages linked in footer'] },
  { id: 'sketch', name: 'Hand-drawn sketch', fits: ['illustra', 'disegn', 'drawing', 'zeichn', 'kids', 'bambin', 'cartoon', 'fumett', 'comic', 'stationery', 'cartoleria', 'craft'],
    avoid: ['bank', 'legal', 'medic'],
    tokens: 'paper #FFFDF7, pencil #2D2D2D; wobbly borders (SVG roughness); handwriting font for accents only',
    rules: ['Doodle borders, arrows and underlines', 'Handwriting only for short accents; body in a readable sans', 'Small hand-drawn icons, consistent stroke'] },
  { id: 'cyber', name: 'Cyberpunk neon', fits: ['gaming', 'gamer', 'esport', 'pc', 'hardware', 'cyber', 'hacker', 'vpn', 'streaming'],
    avoid: ['kids', 'medic', 'legal', 'lusso'],
    tokens: 'black #0D0D0D, neon yellow #FCEE0A, cyan #00F0FF, magenta #FF003C; mono + condensed display; clipped corners',
    rules: ['Angled, clipped corners and HUD lines', 'Neon only on accents and CTAs; body text plain', 'Glitch effects short and off for reduced motion'] },
  { id: 'bauhaus', name: 'Bauhaus', fits: ['design', 'arredament', 'furniture', 'möbel', 'architett', 'architect', 'museo', 'museum', 'scuola', 'school', 'poster'],
    avoid: ['kids', 'bank'],
    tokens: 'red #E53935, blue #1E40AF, yellow #FBC02D, black, off-white; circles, squares, triangles; geometric sans',
    rules: ['Primary shapes as layout elements', 'Strict grid, asymmetric balance', 'Geometric sans (e.g. Futura-like), uppercase labels'] },
  { id: 'pixel', name: 'Pixel art', fits: ['retro gaming', 'videogioc', 'indie game', 'pixel', '8-bit', 'arcade', 'minecraft'],
    avoid: ['lusso', 'legal', 'medic', 'bank'],
    tokens: 'pixel font (Press Start 2P) for headings only; 4-6 flat colours; image-rendering:pixelated; --radius:0',
    rules: ['Pixel sprites and 2px stepped borders', 'Readable sans for body text, pixel font only for titles and buttons', 'Snap sizes to a 4px grid'] },
  { id: 'vaporwave', name: 'Vaporwave', fits: ['vaporwave', 'lo-fi', 'lofi', 'aesthetic', 'synth', 'retro web', 'streetwear'],
    avoid: ['legal', 'medic', 'bank', 'kids'],
    tokens: 'pastel pink #FF71CE, cyan #01CDFE, lilac #B967FF on #1A1A2E; marble statues, sunsets, old-OS windows',
    rules: ['Retro OS windows and gradients as frames for content', 'Irony in visuals, clarity in copy and prices', 'Limit decorative layers to keep it fast'] },
  { id: 'skeuo', name: 'Skeuomorphic', fits: ['strument', 'instrument', 'audio', 'radio', 'hi-fi', 'orologer', 'watchmaker', 'leather', 'pelle', 'leder', 'stationery'],
    avoid: ['minimal', 'saas'],
    tokens: 'real materials: leather, wood, brushed metal; layered shadows; --radius:10px',
    rules: ['Controls look like the physical object (knobs, stitched leather, paper)', 'Textures compressed small (under 60 KB each)', 'Keep labels flat and readable on top of textures'] },
  { id: 'liquidglass', name: 'Liquid glass', fits: ['app', 'ios', 'apple', 'premium', 'tech', 'device', 'wearable'],
    avoid: ['accessib', 'senior', 'anzian'],
    tokens: 'refractive glass: backdrop-filter blur(24px) saturate(180%); specular edge highlight; --radius:28px; content-first neutrals',
    rules: ['Glass only on navigation and controls that float over content', 'Content keeps solid backgrounds and full contrast', 'Fallback to solid panels when backdrop-filter is not supported'] },
  { id: 'nordic', name: 'Scandinavian calm', fits: ['arredo', 'interior', 'home decor', 'wohnen', 'ceramic', 'ceramica', 'keramik', 'candle', 'candel', 'kerzen', 'textile', 'tessil', 'kids clothing'],
    avoid: ['gaming', 'cyber', 'party'],
    tokens: 'warm white #FAF8F5, oat #E9E2D6, sage #A3B18A, charcoal #2F2F2F; soft rounded sans; --radius:12px',
    rules: ['Light, airy product photography on plain backgrounds', 'Soft muted palette, one natural accent', 'Calm grid with big margins; no hard shadows'] },
  { id: 'zen', name: 'Japanese zen', fits: ['sushi', 'ramen', 'tè', 'tea', 'tee', 'matcha', 'bonsai', 'meditaz', 'meditation', 'ikebana', 'japan', 'giappon'],
    avoid: ['party', 'gaming', 'discount'],
    tokens: 'washi white #F7F3EA, sumi ink #1B1B1B, vermilion #D9381E accent; serif + light sans; asymmetric negative space',
    rules: ['Ma (negative space) as the main design element', 'One vermilion accent per screen at most', 'Vertical rhythm, thin dividers, textures of paper or wood'] },
];

export const styleById = (id: string | null | undefined) => WEB_STYLES.find((s) => s.id === id) ?? null;

/** The style that fits a brief best: points for each fitting word, ruled out by an avoid word. Ties go to list order. */
export function pickStyle(brief: string): WebStyle {
  const t = ` ${brief.toLowerCase()} `;
  let best = WEB_STYLES[0];
  let bestScore = 0;
  for (const s of WEB_STYLES) {
    if (s.avoid.some((w) => t.includes(w))) continue;
    const score = s.fits.reduce((n, w) => n + (t.includes(w) ? 1 : 0), 0);
    if (score > bestScore) {
      best = s;
      bestScore = score;
    }
  }
  return best;
}

/** The style as a skill the website bot follows. */
export function styleSkill(s: WebStyle): string {
  return [`Website style: ${s.name}`, `Tokens: ${s.tokens}`, ...s.rules.map((r) => `- ${r}`), `Do not mix in other styles. If the brief clearly needs another, ask Otto.`].join('\n');
}

/** Every style in one line each, for Otto, who picks. */
export const styleMenu = () => WEB_STYLES.map((s) => `${s.id}: ${s.name}`).join('; ');
