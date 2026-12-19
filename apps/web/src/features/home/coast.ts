/* Copyright (C) 2026 LIghtJUNction; SPDX-License-Identifier: AGPL-3.0-or-later */
// The two plates share their geometry and seed. Only the pigment changes.
// All coordinates are in units of 1/1000 of the view height.
type Pen = CanvasRenderingContext2D
const tau = Math.PI * 2
function seedRandom(seed: number) {
  return () =>
    (seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0) / 4294967296
}
function wash(p: Pen, y: number, b: number, ...colors: string[]) {
  const g = p.createLinearGradient(0, y, 0, b)
  colors.forEach((color, i) => g.addColorStop(i / (colors.length - 1), color))
  return g
}
function dot(
  p: Pen,
  x: number,
  y: number,
  w: number,
  h: number,
  color: string,
  rotation = 0
) {
  p.fillStyle = color
  p.beginPath()
  p.ellipse(x, y, w, h, rotation, 0, tau)
  p.fill()
}
function line(
  p: Pen,
  x: number,
  y: number,
  x2: number,
  y2: number,
  color: string,
  width = 1
) {
  p.strokeStyle = color
  p.lineWidth = width
  p.beginPath()
  p.moveTo(x, y)
  p.lineTo(x2, y2)
  p.stroke()
}
export function paintCoast(p: Pen, w: number, dark: boolean, ink: boolean) {
  const random = seedRandom(4734)
  const s = Math.min(1, w / 642)
  const sky = dark ? '#101c3b' : '#6aace4'
  const paper = dark ? '#122338' : '#f8f6ee'
  const nib = dark ? '#dce9e7' : '#213b50'
  const shade = dark ? '#aecad7' : '#3d5667'
  const faint = dark ? '#57819c' : '#9faeb5'
  const mid = dark ? '#1c354d' : '#e2e5df'
  const rim = dark ? '#8aaccf' : '#fffdf0'
  const sunX = w * 0.32
  const sunY = 467
  const sunR = 27 + 13 * s
  const sea = 618
  const cliffX = w * 0.785
  const tone = (light: string, night: string, sketch: string = paper) =>
    ink ? sketch : dark ? night : light
  function shape(
    path: string,
    fill: string | CanvasGradient | null,
    stroke?: string,
    weight = 1
  ) {
    const d = new Path2D(path)
    if (fill) {
      p.fillStyle = fill
      p.fill(d)
    }
    if (stroke) {
      p.strokeStyle = stroke
      p.lineWidth = weight
      p.stroke(d)
      if (ink && weight >= 1.4) {
        p.save()
        p.translate(1.5, -1.1)
        p.globalAlpha *= 0.29
        p.lineWidth = 0.85
        p.stroke(d)
        p.restore()
      }
    }
  }
  function hatch(
    path: string,
    x: number,
    y: number,
    b: number,
    h: number,
    step: number
  ) {
    if (!ink) return
    p.save()
    p.clip(new Path2D(path))
    for (let i = x; i < x + b + h; i += step) {
      line(p, i, y, i - h * 0.66, y + h, faint, step * 0.18)
    }
    p.restore()
  }
  function glow(x: number, y: number, r: number, color: string) {
    const g = p.createRadialGradient(x, y, 0, x, y, r)
    g.addColorStop(0, color)
    g.addColorStop(1, `${color.slice(0, 7)}00`)
    p.fillStyle = g
    p.fillRect(x - r, y - r, r * 2, r * 2)
  }
  p.lineCap = 'round'
  p.lineJoin = 'round'
  p.fillStyle = ink
    ? paper
    : dark
      ? wash(p, 0, sea, sky, '#1d3866', '#3869a3', '#9ca0cb', '#f7b4a2')
      : wash(p, 0, sea, sky, '#83c2ec', '#a4ddf6', '#c7edfa', '#fff0c7')
  p.fillRect(0, 0, w, 1000)
  if (!ink) {
    glow(sunX, sunY, 295 * s, dark ? '#a7ddff70' : '#fff3b6df')
    glow(w * 0.44, sea, 300 * s, dark ? '#ffc99755' : '#fff5d492')
  }
  if (dark && !ink) {
    const stars = seedRandom(127)
    for (let i = 0; i < w * 0.17; i++) {
      const x = stars() * w,
        y = stars() ** 1.65 * 442
      dot(p, x, y, stars() * 0.85 + 0.2, 0.9, '#e4f3ff96')
    }
  }
  const sunColor = tone('#fffff9', '#fffadd', paper)
  p.save()
  if (dark) {
    // Punch a crescent out of the disc so the actual sky shows through.
    const moon = new Path2D()
    moon.rect(0, 0, w, sea)
    moon.moveTo(sunX + sunR * 1.25, sunY - sunR * 0.28)
    moon.arc(sunX + sunR * 0.36, sunY - sunR * 0.28, sunR * 0.89, 0, tau)
    p.clip(moon, 'evenodd')
  }
  dot(p, sunX, sunY, sunR, sunR, sunColor)
  if (ink) {
    p.lineWidth = 1.35
    p.strokeStyle = shade
    p.stroke()
    for (let j = 0; j < 10; j++) {
      const a = j * 0.35 + 2.7
      line(
        p,
        sunX + (sunR + 10) * Math.cos(a),
        sunY + (sunR + 10) * Math.sin(a),
        sunX + (sunR + 14 + (j % 3) * 4) * Math.cos(a),
        sunY + (sunR + 14 + (j % 3) * 4) * Math.sin(a),
        faint,
        1
      )
    }
  } else if (!dark) glow(sunX, sunY, sunR * 1.6, '#fffdf7b8')
  p.restore()
  if (dark && ink) {
    p.save()
    const disc = new Path2D()
    disc.arc(sunX, sunY, sunR, 0, tau)
    p.clip(disc)
    p.beginPath()
    p.arc(sunX + sunR * 0.36, sunY - sunR * 0.28, sunR * 0.89, 0, tau)
    p.strokeStyle = shade
    p.lineWidth = 1.2
    p.stroke()
    p.restore()
  }
  // Layered cumulus. A backlit edge, cool terminator and small trailing tufts.
  const white = tone('#fffdf4', '#a2b8e5')
  const cloudBlue = tone('#d9eef9', '#637fb7', mid)
  const cloudLow = tone('#bcdeef', '#48649a', mid)
  const edge = ink ? shade : undefined
  const cloudPath =
    'M-32 20Q-30 -31 8 -31Q8 -67 47 -72C31 -108 62 -156 92 -155Q100 -199 145 -192C165 -222 208 -206 211 -181Q246 -180 243 -138C274 -149 294 -126 291 -98Q310 -108 324 -84C349 -90 366 -73 366 -54C387 -68 414 -57 422 -41Q440 -52 450 -34C478 -40 484 -18 488 -13Q523 -22 535 -8Q560 -5 585 2Q447 30 329 14Q204 41 35 19Z'
  function bank(
    x: number,
    y: number,
    k: number,
    flip: number,
    opacity: number
  ) {
    p.save()
    p.translate(x, y)
    p.scale(k * flip, k)
    p.globalAlpha = opacity
    shape(cloudPath, white, edge, 1.42 / k)
    p.save()
    p.clip(new Path2D(cloudPath))
    shape(
      'M0 -120Q45 -169 103 -145Q74 -167 135 -188Q109 -174 129 -151C170 -170 193 -146 177 -121Q202 -130 219 -111C193 -113 195 -91 215 -88C245 -112 275 -94 270 -68Q297 -87 310 -62Q345 -80 352 -42Q398 -57 407 -30Q441 -47 456 -17L523 0H640V64H-30V-150Z',
      cloudBlue
    )
    const shadow =
      'M-24 -52C-5 -50 34 -82 64 -56Q61 -95 107 -97Q156 -95 173 -64Q184 -83 214 -69Q236 -63 238 -43Q266 -62 279 -30Q298 -52 333 -32Q348 -47 373 -19Q419 -30 441 -10L560 13L0 66Z'
    shape(shadow, cloudLow, ink ? faint : undefined, 0.8 / k)
    hatch(shadow, 0, -98, 464, 126, 8 / k)
    shape(
      'M-35 -48Q2 -72 15 -54Q30 -108 82 -79C98 -118 124 -114 143 -99Q125 -105 121 -88Q152 -98 171 -72C120 -76 128 -51 146 -41Q179 -73 204 -39Q235 -50 252 -13C210 -28 162 -2 113 -15L-26 0Z',
      white,
      edge,
      1 / k
    )
    shape(
      'M76 -109Q67 -136 106 -148Q83 -136 89 -118ZM212 -82Q252 -110 259 -78Q241 -92 212 -82ZM166 -130Q194 -155 212 -113Q192 -131 166 -130Z',
      white,
      ink ? faint : undefined,
      0.7
    )
    for (let i = 0; i < 19; i++) {
      const u = random() * 470,
        v = random() * 33 - 16
      dot(
        p,
        u,
        v,
        random() * 43 + 9,
        random() * 4 + 1,
        i % 3 === 0 ? cloudBlue : white,
        -0.03
      )
    }
    p.restore()
    for (let i = 0; i < 11; i++) {
      const u = 130 + random() * 477,
        v = -random() * 28 + 26
      line(
        p,
        u,
        v,
        u + random() * 73,
        v - 0.5,
        ink ? faint : white,
        random() * 2.7 + 1
      )
    }
    p.restore()
  }
  const cw = Math.min(1.36, w / 960)
  bank(-125 * cw, 571, cw * 0.9, 1, 0.72)
  bank(w + 38 * cw, 536, cw * 0.89, -1, 0.9)
  bank(-135 * cw, 494, cw, 1, 1)
  bank(w + 94 * cw, 439, cw * 0.8, -1, 0.94)
  // Wind-swept upper trails leave the title and top bar clear.
  p.save()
  p.globalAlpha = ink ? 0.62 : 0.57
  p.scale(cw, Math.max(0.67, cw))
  shape(
    'M-17 105Q103 118 204 166L119 146L151 160Q76 140 -17 133M9 110L-47 77Q110 104 163 137Q83 109 9 110M191 159Q287 211 431 210Q286 220 191 159',
    ink ? null : white,
    ink ? faint : undefined,
    1
  )
  p.restore()
  p.save()
  p.translate(w, 0)
  p.scale(-cw, cw)
  p.globalAlpha = 0.64
  shape(
    'M-10 193Q100 165 194 152Q134 166 105 178Q91 188 237 138Q95 212 -6 216ZM259 128Q343 103 461 90Q306 112 269 133Z',
    ink ? null : white,
    ink ? faint : undefined,
    1
  )
  p.restore()
  // Hazy islands at different distances.
  function ridge(
    x: number,
    b: number,
    height: number,
    depth: number,
    fill: string
  ) {
    const n = 35
    let d = `M${x} ${sea + depth}`
    for (let i = 0; i <= n; i++) {
      const u = i / n
      const v =
        height *
        Math.sin(u * Math.PI) *
        (0.68 +
          0.16 * Math.sin(u * 19) +
          random() * 0.11 +
          0.08 * Math.cos(u * 40))
      d += ` L${x + b * u} ${sea + depth - v}`
    }
    shape(`${d}Z`, fill, ink ? faint : undefined, 1)
  }
  ridge(-0.08 * w, w * 0.7, 57, 0, tone('#96c3df', '#706e9e', paper))
  ridge(0.38 * w, w * 0.6, 45, 0, tone('#b5d3e4', '#8b82ae', paper))
  ridge(0.16 * w, w * 0.18, 27, 0, tone('#729ebf', '#454e80', mid))
  ridge(0.53 * w, w * 0.47, 54, 0, tone('#8ab6d1', '#585989', mid))
  p.fillStyle = ink
    ? paper
    : dark
      ? wash(p, sea, 955, '#8488b6', '#325f98', '#123665', '#092146')
      : wash(p, sea, 920, '#9bdbe7', '#4bbad0', '#189ab7', '#1f7696')
  p.fillRect(0, sea, w, 1000 - sea)
  line(p, 0, sea, w, sea, ink ? shade : rim, 1)
  // Bands of reflected light follow the sun's position.
  for (let i = 0; i < w * 0.69; i++) {
    const y = sea + random() ** 1.52 * 313
    const x = random() * w
    const k = (y - sea) / 306
    const len = (7 + 35 * random()) * (0.4 + k)
    if (!ink || i % 5 === 0) {
      line(
        p,
        x,
        y,
        x + len,
        y + random() - 0.5,
        ink ? faint : i % 2 === 0 ? '#ffffff33' : '#0034622c',
        ink ? 0.86 : 1 + 2.3 * k
      )
    }
  }
  const bay = seedRandom(613)
  if (!ink) {
    glow(sunX, sea, 120, dark ? '#fab7a85e' : '#ffedae8a')
    for (let i = 0; i < 250; i++) {
      const z = bay() ** 1.3,
        x = sunX + (bay() - bay()) * s * (z * 120 + 72),
        y = sea + z * 220
      const k = bay() * 21 + 1
      line(
        p,
        x,
        y,
        x + k,
        y,
        bay() > 0.55 ? '#fffde3c7' : '#ffefc263',
        bay() * (z * 2.2 + 1.5)
      )
    }
  }
  // On the promontory every plane catches the same low light.
  const stone = tone('#54788a', '#243963', mid)
  const rock = tone('#315569', '#152747', mid)
  const lit = tone('#e3bc85', '#967d93')
  const turf = tone('#548758', '#224662', mid)
  const lime = tone('#c2d879', '#799593')
  const pine = tone('#225b55', '#122b49', mid)
  const deep = tone('#123f45', '#0b1d39', mid)
  const branch = ink ? nib : deep
  const detail = ink ? nib : dark ? '#111d39' : '#344454'
  const grass = seedRandom(3277)
  function tree(x: number, y: number, k: number) {
    p.save()
    p.translate(x, y)
    p.scale(k, k)
    line(p, 0, 0, 5, -34, branch, 2)
    shape(
      'M-12 -11Q-11 -15 -5 -16L-11 -16Q-5 -22 -2 -23L-7 -22Q-3 -29 2 -31L0 -31L6 -43L9 -34L7 -34L13 -24L9 -25L16 -20L12 -20L19 -13Q5 -10 -12 -11Z',
      pine,
      edge,
      1.5
    )
    shape(
      'M-12 -11L-5 -16H-11L-2 -23L-7 -22L2 -31L0 -31L6 -43L4 -30L8 -29L0 -24L6 -24L-2 -18L6 -17Z',
      turf,
      ink ? faint : undefined,
      1
    )
    p.restore()
  }
  p.save()
  p.translate(0, 714)
  p.scale(s, s)
  shape(
    'M-11 17L-7 -135L23 -118L49 -124L91 -83L118 -78L126 -58L166 -35L153 -32L162 -14L195 0L66 6Z',
    stone,
    edge,
    1.6
  )
  shape('M-1 -121L57 -105L100 -67L62 -70L79 -48L43 -50L70 2L-1 14Z', rock, edge)
  shape(
    'M-2 -146L42 -125L67 -121L96 -88L120 -77L133 -56L181 -32L120 -41L80 -72L41 -77L-2 -101Z',
    pine,
    edge,
    1.6
  )
  for (let i = 0; i < 30; i++) {
    const x = grass() * 133
    tree(x, -126 + x * 0.58, (1.7 - x * 0.009) * (0.55 + grass() * 0.61))
  }
  for (let i = 0; i < 18; i++) {
    const x = grass() * 115
    dot(p, x, -90 + x * 0.48, 13 * grass() + 7, 9, turf)
  }
  shape('M-4 -67L66 -28L84 -33L105 -14L120 -15L146 -2L0 8Z', pine, edge)
  for (let i = 0; i < 12; i++) {
    const x = grass() * 197
    line(p, x, grass() * 13, x + grass() * 39, 6, ink ? shade : rim, 1.5)
  }
  p.restore()
  p.save()
  p.translate(cliffX, 690)
  p.scale(s, s)
  const end = (w - cliffX) / s + 39
  let lip = ''
  for (let x = end; x > 122; x -= 24) {
    lip += `L${x} ${-69 - grass() * 43}`
  }
  const cliff = `M-178 -2L-139 -19L-135 -34L-113 -48L-107 -79L-83 -100L-62 -128L34 -139L101 -120L${
    end
  } -168V13L-74 6Z`
  shape(cliff, stone, edge, 1.8)
  const face =
    'M-146 -13L-128 -49L-114 -45L-107 -80L-59 -116L-41 -116L-63 -49L-57 -41L-76 -34L-84 -4L-106 -5L-103 -15L-127 -7Z'
  shape(face, lit, edge, 1.4)
  shape(
    'M-144 -13L-111 -33L-119 -16L-101 -24L-94 -61L-79 -89L-51 -99L-77 -23L-61 -34L-86 -3Z',
    tone('#b88b69', '#4e557d', mid),
    ink ? faint : undefined
  )
  shape(
    'M-84 6L-49 -55L-34 -58L-25 -97L23 -116L2 -77L16 -58L-9 -16L94 -18L116 9Z',
    rock,
    edge
  )
  p.save()
  p.clip(new Path2D(cliff))
  for (let x = 36; x < end; x += 16 + grass() * 62) {
    const v = grass() * 39 - 83
    p.save()
    p.translate(x, v)
    p.scale(0.7 + grass() * 0.9, 0.6 + grass() * 0.8)
    shape('M0 0L38 -10L21 39L31 46L6 79L-12 83L-4 53L-14 44Z', rock, edge)
    shape('M0 0L11 7L-3 44L3 49L-12 83L-22 88L-16 56L-21 42Z', stone, edge)
    p.restore()
  }
  p.restore()
  hatch(cliff, -100, -113, end + 100, 139, 7)
  for (let j = 0; j < 47; j++) {
    const x = -116 + grass() * (end + 84),
      y = -grass() * Math.min(95, (x + 155) * 0.8)
    line(
      p,
      x,
      y,
      x - 4 - grass() * 9,
      y + 12,
      ink ? shade : j % 2 ? rock : stone,
      grass() * 3 + 0.7
    )
  }
  shape(
    `M-119 -70Q-107 -96 -71 -119Q-62 -138 -10 -147L90 -138L${end} -193${
      lip
    }L134 -64L82 -88L38 -80L3 -99L-40 -97L-76 -101Z`,
    turf,
    edge,
    2
  )
  shape(
    'M-113 -79L-68 -127Q-35 -155 57 -144L87 -129L-32 -121L-62 -111L-57 -117Z',
    lime,
    edge,
    1
  )
  for (let i = 0; i < Math.min(61, end * 0.29); i++) {
    const u = grass() * end
    tree(u, -111 - Math.min(49, u * 0.15), 0.73 + grass() * 1.1)
  }
  // Keeper's cottage, a tiny path and the rail along the edge.
  shape(
    'M-22 -134L26 -128L7 -119L35 -113L-25 -118L6 -127Z',
    tone('#ffdc99', '#c38986'),
    ink ? faint : undefined
  )
  for (let i = 0; i < 8; i++) {
    line(p, -97 + i * 8, -109 - i * 3, -97 + i * 8, -98 - i * 3, detail, 1.35)
  }
  line(p, -97, -107, -41, -128, detail, 1.3)
  const wall = tone('#fff4d5', '#c0cde1')
  const cool = tone('#aecbda', '#60799c', mid)
  const roof = tone('#c55039', '#934652', mid)
  shape('M10 -135V-160L37 -183L69 -160V-135Z', wall, branch, 1.7)
  shape('M37 -181L79 -180L105 -160V-136H60V-161Z', cool, branch, 1)
  shape('M5 -159L36 -185H84L110 -159H61L36 -178L11 -157Z', roof, branch, 1.6)
  line(p, 36, -184, 84, -184, tone('#ffa961', '#ffa575', nib), 2.3)
  for (const x of [35, 67, 82]) {
    p.fillStyle = detail
    p.fillRect(x, -155, 8, 12)
    p.fillStyle = dark && !ink ? '#ffeaaa' : cool
    p.fillRect(x + 1, -153, 5, 7)
  }
  // Tapered masonry, painted band, gallery, lantern room and weather vane.
  const tower = 'M-31 -134L-19 -269L15 -269L28 -134Q1 -128 -31 -134Z'
  shape(tower, wall, branch, 2.1)
  p.save()
  p.clip(new Path2D(tower))
  const side = 'M-8 -278L28 -276L35 -126L-14 -127Z'
  shape(side, cool, ink ? faint : undefined)
  hatch(side, -16, -273, 48, 147, 5)
  shape('M-26 -271H27V-241L-12 -249L-22 -253Z', stone)
  shape('M-31 -222Q-3 -218 29 -222V-196Q-2 -192 -31 -196Z', roof, edge, 1.6)
  shape(
    'M-31 -222L-10 -220L-11 -194L-32 -195Z',
    tone('#f4804b', '#c66a65'),
    ink ? faint : undefined
  )
  p.restore()
  for (const [x, y] of [
    [-4, -237],
    [1, -188],
    [-16, -154],
  ]) {
    p.fillStyle = detail
    p.fillRect(x, y, 6, 12)
    line(p, x - 1, y + 12, x + 7, y + 12, wall, 1.6)
  }
  shape('M-30 -273H26L18 -264H-22Z', detail, branch, 1)
  shape('M-17 -273L-16 -307H12L14 -273Z', tone('#ffcd78', '#ffb764'), branch, 2)
  line(p, -15, -282, 14, -282, branch, 3)
  line(p, -2, -307, -2, -283, branch, 2)
  for (let i = 0; i < 8; i++) {
    line(p, i * 8 - 30, -273, i * 8 - 30, -289, branch, 1.55)
  }
  line(p, -31, -289, 27, -289, branch, 1.8)
  shape('M-23 -306L-2 -323L19 -306Z', roof, branch, 2.5)
  line(p, -2, -320, -2, -348, branch, 1.6)
  line(p, -8, -338, 5, -338, branch, 1)
  dot(p, -2, -324, 3, 4, detail)
  if (!ink) {
    glow(-5, -295, dark ? 51 : 22, dark ? '#ffcf698c' : '#ffffc571')
    dot(p, -6, -296, 5, 5, '#fffcde')
  }
  for (let i = 0; i < 65; i++) {
    const u = grass() * end - 36,
      v = -116 + grass() * 26 - Math.min(31, u * 0.07)
    dot(
      p,
      u,
      v,
      grass() * 18 + 2,
      grass() * 10 + 3,
      grass() > 0.6 ? pine : turf
    )
  }
  for (let i = 0; i < 16; i++) {
    const x = grass() * (end + 220) - 220,
      y = grass() * 25
    p.save()
    p.translate(x, y)
    p.scale(0.55 + grass(), 0.3 + grass())
    shape('M-17 0L-7 -14L3 -16L15 -3L19 0Z', rock, edge)
    shape('M-16 0L-7 -14L3 -16L-3 -7Z', stone, edge)
    line(p, -26, 1, 31, 1, ink ? shade : rim, 2)
    p.restore()
  }
  p.restore()
  // Near slopes made from overlapping wind-blown brush strokes.
  const meadow = (x: number) =>
    894 -
    97 * Math.pow(Math.abs(x / w - 0.46) * 2, 1.86) +
    18 * Math.sin((x / w) * 8)
  let hill = 'M-1 1004'
  for (let x = -1; x < w + 6; x += 5) hill += `L${x} ${meadow(x)}`
  shape(
    `${hill}V1005Z`,
    ink ? paper : wash(p, 784, 975, turf, pine, deep),
    edge,
    1.8
  )
  for (let i = 0; i < w * 1.38; i++) {
    const x = grass() * w,
      y = meadow(x) + grass() * 70,
      h = 11 + grass() ** 2 * 75
    const drift = grass() * 39
    p.save()
    p.translate(x, y)
    const color = ink
      ? i % 3 === 0
        ? shade
        : faint
      : [turf, lime, pine, deep][i % 4]
    if (ink) line(p, 0, 0, drift, -h, color, grass() * 0.87 + 0.44)
    else shape(`M0 0Q3 -24 ${drift} ${-h}Q9 -21 5 0Z`, color)
    p.restore()
  }
  for (let i = 0; i < w * 0.18; i++) {
    const x = grass() * w,
      y = meadow(x) + grass() * 104 - 9
    const size = grass() ** 2 * 5 + 1.6
    if (y > 925) continue
    const petal = ink
      ? paper
      : i % 3 === 1
        ? dark
          ? '#cf92ac'
          : '#ffb069'
        : dark
          ? '#a2bdd9'
          : '#fffce8'
    line(p, x - 11, y + 39, x, y, branch, 1.5)
    for (let j = 0; j < 5; j++) {
      const a = (j * tau) / 5 + x
      dot(
        p,
        x + size * Math.cos(a),
        y + 0.73 * size * Math.sin(a),
        size * 0.86,
        size * 0.5,
        petal,
        a
      )
      if (ink && size > 3) {
        p.strokeStyle = shade
        p.lineWidth = 1
        p.stroke()
      }
    }
    dot(p, x, y, size * 0.61, size * 0.47, ink ? nib : '#f4ad43')
  }
  // Quiet lower margin for the two unframed controls.
  p.fillStyle = wash(p, 862, 975, `${ink ? paper : deep}00`, ink ? paper : deep)
  p.fillRect(0, 862, w, 138)
  // A faint tooth across the cel fills keeps broad washes from looking plastic.
  const grain = seedRandom(486)
  for (let i = 0; i < w * 15; i++) {
    p.fillStyle = ink ? '#71839711' : i % 2 ? '#fffcdf12' : '#0018310d'
    p.fillRect(grain() * w, grain() * 1000, grain() * 2.8 + 0.5, 1.25)
  }
}

// Reuse the same clock on both sides of the brush edge.
export function animateCoast(
  p: Pen,
  w: number,
  dark: boolean,
  ink: boolean,
  t: number
) {
  const s = Math.min(1, w / 642)
  const pen = dark ? '#dce9e7' : '#213b50'
  const light = ink ? pen : dark ? '#c8deff' : '#fffdeb'
  const hull = ink ? pen : dark ? '#111a37' : '#214259'
  p.save()
  p.lineCap = 'round'
  const spark = seedRandom(6322)
  for (let i = 0; i < 82; i++) {
    const a = spark() * tau
    const k = Math.max(0, Math.sin(t * (0.78 + spark()) + a))
    const x = (0.46 + (spark() - spark()) * 0.45) * w + Math.sin(t + a) * 6
    const y = 646 + spark() * 179
    const length = spark() * 27
    const opacity = (k - 0.24) / 0.76
    if (opacity <= 0 || (x > 0.785 * w - 160 * s && y < 714)) continue
    p.globalAlpha = opacity * (ink ? 0.5 : 0.9)
    line(p, x, y, x + length * k, y, light, 1.6)
    if (i % 7 === 1) line(p, x + 3, y - 4 * k, x + 3, y + 4 * k, light, 1.2)
  }
  p.globalAlpha = 1
  p.save()
  const shipX = w * (0.423 + 0.04 * Math.sin(t * 0.17))
  p.translate(shipX, 742 + Math.sin(1.48 * t) * 2)
  p.scale(s, s)
  for (let i = 0; i < 12; i++) {
    const dx = Math.sin(i * 3 + t * 2) * 6,
      y = 14 + i * 4
    p.globalAlpha = 0.53 - i * 0.035
    line(
      p,
      dx - 23 + i * 1.7,
      y,
      dx + 24 - i * 1.5,
      y,
      i % 3 === 0 ? hull : light,
      2
    )
  }
  p.globalAlpha = 1
  p.rotate(0.052 * Math.sin(t * 1.31))
  line(p, -69, 6, 56, 6, light, 2)
  line(p, 0, -96, 0, 1, hull, 2)
  for (const [d, color] of [
    [
      'M-4 -86Q-29 -43 -28 -9Q-17 -16 -4 -11Z',
      ink ? (dark ? '#122338' : '#f8f6ee') : dark ? '#b5ccdf' : '#fffdf0',
    ],
    [
      'M4 -79Q30 -51 38 -12L4 -8Z',
      ink ? (dark ? '#1c354d' : '#e2e5df') : dark ? '#7ea1cb' : '#fff2c3',
    ],
    ['M0 -96L-23 -91L0 -88Z', ink ? pen : '#c4503a'],
    ['M-37 -3L46 -4L32 6L-28 6Z', hull],
  ]) {
    const path = new Path2D(d)
    p.fillStyle = color
    p.fill(path)
    if (ink) {
      p.strokeStyle = pen
      p.lineWidth = 1.45
      p.stroke(path)
    }
  }
  p.restore()
  // Travelling gulls catch the updraft, banking independently.
  const flock = 0.465 * w + Math.sin(t * 0.13) * 0.116 * w
  for (const [x, y, k, a] of [
    [-47, 407, 0.78, 1],
    [24, 452, 1.2, 0],
    [72, 422, 0.65, 2],
    [95, 467, 0.42, 3],
    [-65, 379, 0.43, 4],
  ]) {
    p.save()
    p.translate(
      flock + x * s + Math.sin(t * 0.45 + a) * 10 * s,
      y + Math.sin(t * 0.61 + a) * 9
    )
    p.rotate(0.19 * Math.cos(t * 0.58 + a) - 0.18)
    p.scale(k * s, k * s)
    const h = Math.sin(t * 2.3 + a) * 8 - 7
    p.fillStyle = ink ? pen : dark ? '#eef5fe' : '#264665'
    p.beginPath()
    p.moveTo(-20, h + 3)
    p.quadraticCurveTo(-10, h - 6, 0, -2)
    p.quadraticCurveTo(6, h - 7, 23, h - 2)
    p.quadraticCurveTo(10, h - 3, 2, 2)
    p.quadraticCurveTo(0, 4, -3, 1)
    p.quadraticCurveTo(-10, h - 1, -20, h + 3)
    p.fill()
    p.restore()
  }
  // Fixed roots and blade lengths: visibility changes in the sea cannot move the meadow.
  const reeds = seedRandom(8113)
  for (let i = 0; i < 52; i++) {
    const x = reeds() * w,
      y =
        898 -
        90 * (2 * (x / w - 0.46)) ** 2 +
        18 * Math.sin((x / w) * 8) +
        reeds() * 34
    const gust = 10 * Math.sin(t * 1.3 + x * 0.014) + Math.cos(t * 0.9) * 6
    const h = reeds() * 68 + 23
    const tip = x + 27 + gust
    p.strokeStyle = ink ? pen : dark ? '#38708b' : '#86af61'
    p.lineWidth = 1.4
    p.beginPath()
    p.moveTo(x, y)
    p.quadraticCurveTo(x + 6, y - h * 0.74, tip, y - h)
    p.stroke()
    if (i % 3 === 1) {
      dot(
        p,
        tip,
        y - h,
        2.6,
        7,
        ink ? pen : dark ? '#82a8c0' : '#ecd478',
        0.69 + gust * 0.018
      )
    }
  }
  p.restore()
}
