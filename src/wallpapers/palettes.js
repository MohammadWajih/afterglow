// The jellies' palettes (?tint=): each hue a bell, glow and tentacle colour,
// plus the water's deep and snow colours. Shared by jellyfish.js and the
// light clock (lightclock.js), so a clock and a jelly look like one world.
export const TINTS = {
  natural: {
    hues: [
      { bell: [255, 120, 205], glow: [255, 70, 170], tent: [255, 160, 220] }, // pink
      { bell: [170, 130, 255], glow: [140, 90, 255], tent: [200, 170, 255] }, // violet
      { bell: [90, 225, 255], glow: [40, 190, 255], tent: [150, 240, 255] }, // cyan
      { bell: [255, 170, 120], glow: [255, 120, 70], tent: [255, 200, 160] }, // peach
      { bell: [255, 215, 100], glow: [255, 180, 40], tent: [255, 230, 150] }, // gold
      { bell: [120, 255, 200], glow: [60, 240, 170], tent: [170, 255, 220] }, // mint
    ],
    deep: [50, 105, 175], snow: [150, 180, 210],
  },
  cool: {
    hues: [
      { bell: [90, 225, 255], glow: [40, 190, 255], tent: [150, 240, 255] }, // cyan
      { bell: [110, 160, 255], glow: [60, 110, 255], tent: [160, 195, 255] }, // blue
      { bell: [120, 255, 220], glow: [50, 230, 190], tent: [170, 255, 230] }, // aqua
      { bell: [150, 140, 255], glow: [110, 90, 255], tent: [190, 180, 255] }, // blue-violet
      { bell: [80, 210, 200], glow: [30, 180, 175], tent: [140, 230, 220] }, // teal
      { bell: [170, 220, 255], glow: [120, 190, 255], tent: [205, 235, 255] }, // ice
    ],
    deep: [35, 85, 170], snow: [140, 185, 225],
  },
  grey: {
    hues: [
      { bell: [235, 240, 248], glow: [255, 255, 255], tent: [210, 215, 225] }, // pearl
      { bell: [185, 192, 205], glow: [230, 235, 245], tent: [165, 172, 185] }, // silver
      { bell: [215, 215, 215], glow: [245, 245, 245], tent: [180, 180, 180] }, // light grey
      { bell: [160, 165, 175], glow: [210, 215, 225], tent: [140, 145, 155] }, // slate
      { bell: [245, 242, 235], glow: [255, 255, 250], tent: [215, 212, 205] }, // warm white
    ],
    deep: [70, 74, 82], snow: [170, 175, 185],
  },
  warm: {
    hues: [
      { bell: [255, 130, 120], glow: [255, 80, 70], tent: [255, 170, 160] }, // coral
      { bell: [255, 120, 180], glow: [255, 70, 140], tent: [255, 165, 205] }, // rose
      { bell: [255, 170, 120], glow: [255, 120, 70], tent: [255, 200, 160] }, // peach
      { bell: [255, 215, 100], glow: [255, 180, 40], tent: [255, 230, 150] }, // gold
      { bell: [255, 150, 70], glow: [255, 110, 30], tent: [255, 190, 130] }, // amber
      { bell: [255, 105, 150], glow: [240, 60, 110], tent: [255, 150, 185] }, // raspberry
    ],
    deep: [120, 55, 70], snow: [220, 175, 160],
  },
};

// ---- the other wallpapers' palettes, here so the clock can wear them
// (clockcolours.js) ----

const C = (r, g, b) => [r / 255, g / 255, b / 255];

// Paw prints: one colour per walk, and what prints cool to as they fade
export const PAWS = {
  natural: {
    old: C(175, 135, 205),
    tints: [
      C(255, 176, 150), // peach
      C(255, 150, 190), // rose
      C(255, 204, 128), // amber
      C(210, 175, 255), // lilac
      C(150, 235, 210), // mint
      C(140, 205, 255), // sky
      C(255, 130, 130), // coral
      C(170, 160, 255), // periwinkle
      C(255, 230, 150), // honey
      C(240, 150, 255), // orchid
      C(120, 235, 240), // aqua
    ],
  },
  cool: {
    old: C(110, 120, 200),
    tints: [C(140, 205, 255), C(120, 235, 240), C(150, 235, 210), C(170, 160, 255), C(110, 160, 255), C(190, 225, 255), C(100, 215, 200)], // sky, aqua, mint, periwinkle, blue, ice, teal
  },
  grey: {
    old: C(110, 112, 120),
    tints: [C(240, 242, 248), C(200, 205, 215), C(220, 220, 220), C(175, 180, 190), C(245, 240, 232)], // pearl, silver, light grey, slate, warm white
  },
  warm: {
    old: C(170, 90, 110),
    tints: [C(255, 176, 150), C(255, 150, 190), C(255, 204, 128), C(255, 130, 130), C(255, 230, 150), C(255, 160, 90), C(255, 110, 160)], // peach, rose, amber, coral, honey, tangerine, raspberry
  },
};

// Cloud sea: the glow's colour at night, in the middle and when bright, and
// the shade in the valleys
export const CLOUDS = {
  natural: { glow: [[0.22, 0.26, 0.7], [0.95, 0.33, 0.5], [1.0, 0.52, 0.14]], amb: [0.1, 0.09, 0.17] },
  cool: { glow: [[0.1, 0.3, 0.75], [0.2, 0.7, 0.9], [0.45, 0.92, 1.0]], amb: [0.05, 0.09, 0.17] },
  grey: { glow: [[0.5, 0.53, 0.6], [0.76, 0.78, 0.83], [0.96, 0.96, 0.98]], amb: [0.09, 0.095, 0.11] },
  warm: { glow: [[0.65, 0.2, 0.3], [1.0, 0.4, 0.34], [1.0, 0.62, 0.22]], amb: [0.15, 0.08, 0.09] },
};

// Shimmer: the water's colour and the sunlight's
export const SHIMMER = {
  natural: { water: [0.05, 0.3, 0.4], glint: [1.0, 0.94, 0.8] },
  warm: { water: [0.3, 0.13, 0.08], glint: [1.0, 0.74, 0.38] },
  cool: { water: [0.09, 0.15, 0.32], glint: [0.82, 0.9, 1.0] },
  grey: { water: [0.15, 0.16, 0.18], glint: [0.95, 0.96, 0.98] },
  green: { water: [0.04, 0.28, 0.17], glint: [0.49, 1.0, 0.75] },
};

// Under the surface: the sky seen through the water, the sun, the haze of the
// far water, the deep, the dark below, the light shafts; times of day (natural
// = noon), each with the sun's elevation and azimuth (radians, right of ahead);
// at night the moon is a dimmer sun (dim scales sky, sun and shafts)
export const UNDERSEA = {
  natural: { sky: [0.55, 0.9, 1.0], sun: [0.95, 1.0, 1.0], haze: [0.0, 0.1, 0.2], deep: [0.0, 0.045, 0.11], dark: [0.0, 0.008, 0.024], ray: [0.45, 0.85, 1.0], sunE: 0.62, sunA: 0.05 },
  morning: { sky: [1.0, 0.86, 0.7], sun: [1.0, 0.94, 0.8], haze: [0.02, 0.07, 0.14], deep: [0.0, 0.03, 0.07], dark: [0.0, 0.006, 0.016], ray: [1.0, 0.82, 0.62], sunE: 0.3, sunA: -0.3 },
  dusk: { sky: [1.0, 0.82, 0.72], sun: [1.0, 0.95, 0.85], haze: [0.12, 0.07, 0.2], deep: [0.04, 0.02, 0.09], dark: [0.008, 0.003, 0.02], ray: [1.0, 0.75, 0.6], sunE: 0.26, sunA: 0.32 },
  night: { sky: [0.42, 0.55, 0.85], sun: [0.8, 0.85, 0.95], haze: [0.0, 0.012, 0.05], deep: [0.0, 0.006, 0.03], dark: [0.0, 0.002, 0.01], ray: [0.3, 0.4, 0.7], sunE: 0.42, sunA: 0.18, dim: 0.55 },
  green: { sky: [0.65, 1.0, 0.82], sun: [0.92, 1.0, 0.95], haze: [0.01, 0.17, 0.1], deep: [0.0, 0.06, 0.03], dark: [0.0, 0.008, 0.004], ray: [0.45, 1.0, 0.7], sunE: 0.42, sunA: 0.18 },
};

// Marble and satin (after the owner's hand-made wallpapers): the light's colour,
// its brightest, and the dark tint in the pools and hollows. natural = the
// owner's wine on black with a teal shadow; emerald = deep green with a jade
// sheen (satin's own colour, picked 2026-12-03; marble keeps wine)
const WINE = { line: [0.62, 0.07, 0.3], hi: [1.0, 0.42, 0.64], shade: [0.02, 0.13, 0.14] };
const EMERALD = { line: [0.02, 0.46, 0.28], hi: [0.52, 0.98, 0.74], shade: [0.02, 0.05, 0.1] };
export const MARBLE = {
  natural: WINE,
  emerald: EMERALD,
  cool: { line: [0.2, 0.4, 0.95], hi: [0.72, 0.88, 1.0], shade: [0.12, 0.03, 0.16] },
  warm: { line: [0.85, 0.3, 0.08], hi: [1.0, 0.76, 0.42], shade: [0.02, 0.05, 0.12] },
  grey: { line: [0.55, 0.57, 0.62], hi: [0.95, 0.96, 1.0], shade: [0.05, 0.06, 0.08] },
  green: { line: [0.2, 1.0, 0.6], hi: [0.6, 1.0, 0.8], shade: [0.02, 0.06, 0.12] },
};
// Satin: emerald by default, so it doesn't look like marble
// (docs/ideas/satin-colours-mockup.html); wine is a choice
export const SATIN = { ...MARBLE, natural: EMERALD, wine: WINE };
delete SATIN.emerald; // it's satin's natural

// Cat (id blackcat): its rim light at the top of the cat (a) and at its feet (b), and
// its eyes. Named after real cats (the owner's and friends'); lucky is the
// default; green is the brand's
export const BLACKCAT = {
  // the default, after Lucky: warm lamp light on top, the monitors' blue lower down, amber eyes
  lucky: { a: [1, 0.7, 0.42], b: [0.35, 0.55, 1], eye: [0.95, 0.6, 0.24] },
  // Nooshie: silver grey, copper eyes
  nooshie: { a: [0.95, 0.96, 1], b: [0.56, 0.6, 0.68], eye: [1, 0.56, 0.2] },
  // Sylvester: pale gold into orange, green eyes
  sylvester: { a: [1, 0.85, 0.55], b: [1, 0.42, 0.2], eye: [0.55, 1, 0.45] },
  // Mishka: light brown, golden eyes
  mishka: { a: [1, 0.86, 0.68], b: [0.74, 0.5, 0.32], eye: [1, 0.84, 0.3] },
  green: { a: [0.85, 1, 0.93], b: [0.2, 1, 0.6], eye: [0.78, 1, 0.35] },
};

// Planet: two colours, the first at the top of the globe and the rings' rim,
// the second at the bottom and the inner rings. natural = the jellies' pink to violet
export const PLANET = {
  natural: { a: [1.0, 0.56, 0.78], b: [0.5, 0.4, 1.0] },
  cool: { a: [0.85, 0.97, 1.0], b: [0.25, 0.55, 1.0] },
  warm: { a: [1.0, 0.85, 0.5], b: [1.0, 0.3, 0.15] },
  grey: { a: [0.97, 0.97, 1.0], b: [0.5, 0.53, 0.6] },
  green: { a: [0.92, 1.0, 0.96], b: [0.2, 1.0, 0.6] },
};

// World map: the faint light of thinly lit land (dim), the light of dense
// regions (land) and the white of city centres (city). grey and pink fade
// down the map instead, from the north (top) to the south (bottom).
// green is the default and the brand's own: --dim, --fg and a near-white
export const WORLDMAP = {
  green: { dim: [0.3, 0.56, 0.43], land: [0.2, 1.0, 0.6], city: [0.92, 1.0, 0.96] },
  cool: { dim: [0.14, 0.14, 0.7], land: [0.25, 0.85, 1.0], city: [0.92, 1.0, 1.0] },
  warm: { dim: [0.55, 0.3, 0.08], land: [1.0, 0.8, 0.4], city: [1.0, 0.98, 0.9] },
  grey: { top: [0.9, 0.94, 1.0], bottom: [0.62, 0.68, 0.8], city: [1.0, 1.0, 1.0] },
  pink: { top: [1.0, 0.5, 0.72], bottom: [0.5, 0.36, 1.0], city: [1.0, 0.9, 0.82] },
};

// Ink: the plume (violet body, magenta, teal, gold where the folds turn), the
// light inside it (core) and the far veil behind. bluegold and red are its own
export const INK = {
  natural: { violet: [0.16, 0.04, 0.38], mag: [1, 0.22, 0.5], teal: [0.1, 0.75, 0.85], gold: [1, 0.72, 0.38], core: [1, 0.9, 0.85], veil: [0.25, 0.2, 0.6] },
  bluegold: { violet: [0.03, 0.05, 0.22], mag: [0.2, 0.42, 1], teal: [0.55, 0.82, 1], gold: [1, 0.74, 0.32], core: [1, 0.9, 0.7], veil: [0.15, 0.25, 0.6] },
  red: { violet: [0.22, 0.02, 0.05], mag: [1, 0.14, 0.12], teal: [1, 0.42, 0.14], gold: [1, 0.82, 0.55], core: [1, 0.85, 0.7], veil: [0.45, 0.08, 0.12] },
  green: { violet: [0.02, 0.12, 0.07], mag: [0.2, 1, 0.6], teal: [0.49, 1, 0.75], gold: [0.8, 1, 0.9], core: [0.85, 1, 0.9], veil: [0.1, 0.4, 0.3] },
};

// Sakura
export const SAKURA = {
  natural: { pale: [1.0, 0.86, 0.92], petal: [1.0, 0.62, 0.78], deep: [0.95, 0.36, 0.56], heart: [1.0, 0.4, 0.55], bark: [0.5, 0.34, 0.36], leaf: [0.42, 0.48, 0.22], moon: [0.85, 0.88, 0.95], anther: [1.0, 0.84, 0.5] },
  cool: { pale: [0.9, 0.95, 1.0], petal: [0.72, 0.82, 1.0], deep: [0.5, 0.58, 0.95], heart: [0.6, 0.55, 1.0], bark: [0.45, 0.48, 0.58], leaf: [0.3, 0.48, 0.45], moon: [0.85, 0.92, 1.0], anther: [0.95, 0.97, 1.0] },
  warm: { pale: [1.0, 0.9, 0.8], petal: [1.0, 0.68, 0.55], deep: [0.98, 0.45, 0.38], heart: [1.0, 0.5, 0.3], bark: [0.62, 0.42, 0.32], leaf: [0.5, 0.48, 0.2], moon: [1.0, 0.9, 0.75], anther: [1.0, 0.8, 0.4] },
  grey: { pale: [0.95, 0.95, 0.95], petal: [0.78, 0.78, 0.8], deep: [0.55, 0.55, 0.58], heart: [0.7, 0.7, 0.72], bark: [0.42, 0.42, 0.42], leaf: [0.4, 0.4, 0.4], moon: [0.92, 0.92, 0.92], anther: [1.0, 1.0, 1.0] },
  green: { pale: [0.8, 1.0, 0.9], petal: [0.3, 1.0, 0.6], deep: [0.15, 0.75, 0.45], heart: [0.5, 1.0, 0.75], bark: [0.3, 0.56, 0.43], leaf: [0.2, 0.6, 0.4], moon: [0.75, 1.0, 0.86], anther: [0.85, 1.0, 0.7] },
};

// Constellation
export const CONSTELLATION = {
  natural: { sky: C(1, 2, 6), dust: C(70, 60, 130), star: C(225, 232, 255), bright: C(255, 244, 220), line: C(120, 160, 235), label: C(215, 170, 85) }, // the names in a chart's gold
  cool: { sky: C(0, 3, 8), dust: C(40, 80, 140), star: C(200, 230, 255), bright: C(225, 245, 255), line: C(80, 185, 255), label: C(90, 140, 190) },
  warm: { sky: C(6, 2, 2), dust: C(130, 70, 60), star: C(255, 235, 210), bright: C(255, 225, 175), line: C(255, 160, 90), label: C(190, 135, 100) },
  grey: { sky: C(3, 3, 3), dust: C(90, 90, 95), star: C(225, 225, 230), bright: C(250, 250, 250), line: C(160, 165, 175), label: C(130, 132, 138) },
  green: { sky: C(0, 4, 2), dust: C(40, 110, 80), star: C(51, 255, 153), bright: C(255, 255, 255), line: C(125, 255, 192), label: C(77, 143, 110) },
};

// Star trails; "colour": each star its own temperature, cool to hot
export const STAR_COOL = [0.7, 0.82, 1.0];
export const STAR_HOT = [1.0, 0.78, 0.55];
export const STARTRAILS = {
  natural: { star: [0.88, 0.91, 1.0], rock: [0.55, 0.56, 0.6], haze: [0.5, 0.52, 0.58], bg: [0.012, 0.014, 0.02] },
  warm: { star: [1.0, 0.9, 0.78], rock: [0.46, 0.4, 0.36], haze: [0.6, 0.5, 0.42], bg: [0.02, 0.014, 0.012] },
  cool: { star: [0.75, 0.88, 1.0], rock: [0.34, 0.4, 0.5], haze: [0.4, 0.5, 0.65], bg: [0.008, 0.012, 0.024] },
  green: { star: [0.55, 1.0, 0.78], rock: [0.28, 0.45, 0.38], haze: [0.3, 0.6, 0.45], bg: [0.006, 0.016, 0.012] },
  colour: { star: null, rock: [0.42, 0.43, 0.46], haze: [0.5, 0.52, 0.58], bg: [0.012, 0.014, 0.02] },
};

// Currents: the hues its strands run through, a loop
export const CURRENTS = {
  natural: [C(90, 215, 255), C(120, 120, 255), C(200, 110, 255), C(255, 95, 165), C(255, 160, 100), C(235, 110, 190), C(120, 130, 255)],
  cool: [C(80, 225, 220), C(60, 160, 255), C(95, 100, 255), C(150, 190, 255)],
  warm: [C(255, 205, 100), C(255, 130, 70), C(255, 85, 110), C(230, 80, 170), C(255, 120, 90)],
  grey: [C(240, 242, 248), C(150, 156, 170), C(205, 208, 215), C(120, 125, 138)],
  green: [C(51, 255, 153), C(125, 255, 192), C(30, 190, 115), C(170, 255, 215)],
};

// Magnet: the two kinds of pole
export const MAGNET = {
  natural: { plus: C(255, 110, 190), minus: C(95, 145, 255) },
  cool: { plus: C(110, 235, 225), minus: C(90, 120, 255) },
  warm: { plus: C(255, 190, 95), minus: C(255, 85, 110) },
  grey: { plus: C(245, 245, 250), minus: C(140, 148, 165) },
  green: { plus: C(125, 255, 192), minus: C(51, 255, 153) },
};

// Attractor and silk: two hues each runs between (and silk's light from behind)
export const ATTRACTOR = {
  natural: { a: C(70, 115, 255), b: C(255, 75, 165) },
  cool: { a: C(60, 130, 255), b: C(95, 240, 225) },
  warm: { a: C(255, 80, 95), b: C(255, 190, 90) },
  grey: { a: C(130, 138, 155), b: C(240, 242, 248) },
  green: { a: C(40, 190, 115), b: C(125, 255, 192) },
};
/** Drape's palette names into SILK's: its default ("" / natural) is SILK.cool,
 * its "pink" SILK.natural */
export const drapeTint = (tint) => (!tint || tint === "natural" ? "cool" : tint === "pink" ? "natural" : tint);
export const SILK = {
  natural: { a: C(125, 85, 255), b: C(255, 85, 155), rim: C(40, 120, 220) },
  cool: { a: C(70, 110, 255), b: C(85, 220, 225), rim: C(90, 80, 230) },
  warm: { a: C(255, 90, 80), b: C(255, 180, 90), rim: C(200, 50, 110) },
  grey: { a: C(150, 156, 170), b: C(235, 237, 243), rim: C(110, 118, 135) },
  green: { a: C(51, 255, 153), b: C(125, 255, 192), rim: C(30, 140, 120) },
};

// The techy wallpapers' phosphors: green = the brand (P1/P31), amber (P3),
// ice (P7's blue-white flash colour), white (P4)
export const PHOSPHORS = {
  green: { ink: [0.2, 1.0, 0.6], dim: [0.08, 0.42, 0.26], flash: [0.85, 1.0, 0.95] },
  amber: { ink: [1.0, 0.68, 0.2], dim: [0.45, 0.28, 0.06], flash: [1.0, 0.95, 0.8] },
  ice: { ink: [0.55, 0.85, 1.0], dim: [0.18, 0.32, 0.48], flash: [0.95, 0.98, 1.0] },
  white: { ink: [0.88, 0.9, 0.95], dim: [0.32, 0.34, 0.38], flash: [1, 1, 1] },
};

// Black hole: the gas by temperature, cold (outer edge) to hot (inner edge,
// the side coming towards you), 0-1; plus the stars
// Event horizon: colour stops by heat, from the cold outer gas to white-hot
// (natural = violet, the reel's magenta to white). native eventhorizon.rs stops() keeps the same numbers.
export const EVENTHORIZON = {
  natural: { stops: [[0.1, 0.06, 0.3], [0.3, 0.2, 0.85], [0.66, 0.22, 0.96], [1, 0.36, 0.88], [1, 0.93, 1]] },
  fire: { stops: [[0.25, 0.04, 0.02], [0.7, 0.15, 0.04], [1, 0.42, 0.1], [1, 0.72, 0.36], [1, 0.97, 0.9]] },
  cool: { stops: [[0.03, 0.08, 0.25], [0.1, 0.3, 0.8], [0.25, 0.6, 1], [0.6, 0.85, 1], [0.95, 0.99, 1]] },
  teal: { stops: [[0.02, 0.1, 0.12], [0.04, 0.36, 0.42], [0.1, 0.76, 0.78], [0.5, 0.95, 0.92], [0.93, 1, 1]] },
  green: { stops: [[0.02, 0.12, 0.08], [0.06, 0.4, 0.26], [0.2, 1, 0.6], [0.49, 1, 0.75], [0.95, 1, 0.97]] },
};

export const BLACKHOLE = {
  fire: { heat: [[0.45, 0.05, 0.02], [0.95, 0.32, 0.06], [1, 0.72, 0.35], [1, 0.95, 0.85], [0.8, 0.9, 1]], star: [0.75, 0.82, 1] },
  natural: { heat: [[0.3, 0.08, 0.45], [0.75, 0.25, 0.75], [1, 0.55, 0.75], [1, 0.88, 0.9], [0.8, 0.95, 1]], star: [0.75, 0.8, 1] },
  cool: { heat: [[0.05, 0.1, 0.4], [0.15, 0.35, 0.9], [0.4, 0.7, 1], [0.85, 0.95, 1], [1, 1, 1]], star: [0.8, 0.85, 1] },
  green: { heat: [[0.02, 0.2, 0.1], [0.1, 0.6, 0.35], [0.2, 1, 0.6], [0.7, 1, 0.85], [1, 1, 1]], star: [0.5, 0.85, 0.65] },
  // after a long-exposure picture: a red outer edge, blue, white-hot inside
  spectrum: { heat: [[0.55, 0.05, 0.03], [1, 0.24, 0.1], [0.22, 0.35, 0.9], [0.65, 0.78, 1], [1, 1, 1]], star: [0.8, 0.85, 1] },
};
