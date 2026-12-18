/* Copyright (C) 2026 LIghtJUNction; SPDX-License-Identifier: AGPL-3.0-or-later */
// Fullscreen triangle. Only the part below the navigation and the controls
// is rasterised. The orbit owns the clock, visibility and motion preferences.
const vertex = `attribute vec2 position;
varying vec2 uv;
void main(){ uv = position*.5+.5; gl_Position=vec4(position,0.,1.); }`
const fragment = `precision highp float;
uniform vec2 size;
uniform float clock, night;
uniform sampler2D letters;
uniform vec3 ripple;
uniform vec2 label;
varying vec2 uv;

float hash(vec2 p) {
  vec3 q = fract(vec3(p.xyx)*vec3(.1031,.1030,.0973));
  q += dot(q,q.yzx+33.33);
  return fract((q.x+q.y)*q.z);
}
float noise(vec2 p) {
  vec2 i=floor(p), f=fract(p);
  f=f*f*(3.-2.*f);
  return mix(mix(hash(i),hash(i+vec2(1,0)),f.x),
    mix(hash(i+vec2(0,1)),hash(i+1.),f.x),f.y);
}
float sq(float x){ return x*x; }
vec3 tint(vec3 sun, vec3 moon) {return mix(sun,moon,night);}
float swell(vec2 v) {
  return noise(v)+.42*noise(v*2.23+clock*.42)+.19*noise(v*5.4-clock*.71);
}
// Light converges along moving folds on the sand and rock faces.
float focus(vec2 v) {
  vec2 p=v+vec2(noise(v*.85+clock*.17),noise(v*.86-clock*.18))*1.45;
  float n=abs(noise(p)-.51);
  return .14*exp(-5.*n)+.36*exp(-32.*n);
}
vec3 stone(vec3 sea, vec2 p, vec2 c, vec2 radius, float mist, float pattern) {
  vec2 q=(p-c)/radius;
  float d=dot(q,q)+.26*(pattern-.7);
  if(d>1.) return sea;
  float z=sqrt(1.-d);
  float sun=clamp(.12+.39*z-.6*q.y-.4*sign(c.x)*q.x+.22*(pattern-.7),0.,1.);
  vec3 rock=mix(tint(vec3(.01,.38,.58),vec3(.012,.036,.11)),
                tint(vec3(.57,.85,.85),vec3(.08,.30,.44)),sun);
  vec2 facet=vec2(q.x,q.y-z*.65);
  float vein=focus(3.4*facet+c*12.);
  rock+=tint(vec3(.98,.80,.51),vec3(.24,.65,.85))*vein*sun;
  rock+=tint(vec3(.53,.045,.014),vec3(.13,.05,.21))*
    smoothstep(.61,.73,noise(facet*vec2(2.4,4.)+c*12.))*sun;
  return mix(rock,sea,mist);
}
void main(){
  vec2 v=vec2(uv.x,1.-uv.y);
  float t=clock;
  float aspect=size.x/size.y;
  vec2 p=vec2((v.x-.5)*aspect,v.y-.235);
  float x=p.x;
  float r=length(p-ripple.xy);
  float impulse=sin(62.*(r-ripple.z*.44))*exp(-sq((r-ripple.z*.44)*10.)-ripple.z*2.);
  float h=.016*sin(13.*x+t*1.1)+.012*sin(23.*x-t*.9)+
    .028*(swell(vec2(x*9.,t*.44))-.8)+.014*(noise(vec2(x*92.,-t*1.4))-.5)+.022*impulse;
  // Protect the foot of the L from disappearing behind a whole crest.
  float initial=1.-smoothstep(.052,.104,abs((v.x-.5)/label.x+.37));
  float y=p.y-mix(h,max(h*.48,-.005)+.007,initial);
  vec2 w=vec2(x*9.,p.y*30.);
  float fold=swell(w+vec2(.7*t,-.48*t));
  float n=swell(w*vec2(1.63,1.85)+fold*1.7-vec2(t,.38*t));
  n+=.20*(noise(w*6.+fold*2.-t)-.5);
  float facet=abs(n-.8);
  vec2 glyph=vec2((v.x-.5)/label.x+.5,(v.y-.235+.814*label.y)/label.y);
  glyph.y+=(.078-.053*initial)*(.7-fold)*smoothstep(-.065,.02,y);
  float mask=texture2D(letters,clamp(glyph,.01,.99)).a;
  vec3 glass=tint(vec3(.03,.37,.47),vec3(.26,.65,.97))+
    tint(vec3(.14,.32,.22),vec3(.34,.20,.06))*fold+
    .42*exp(-facet*17.);
  if(y<-.001){
    gl_FragColor=vec4(glass,mask);
    return;
  }
  float path=exp(-sq(x/(.26+.25*aspect)));
  float spread=exp(-sq(x/(.24+p.y*.84)));
  float shelf=.24+.058*path+.035*(fold-.8);
  float reflection=1.-smoothstep(.04,shelf,y);
  float deep=smoothstep(.01,.7,y);
  vec3 base=mix(tint(vec3(.025,.75,.86),vec3(.03,.24,.45)),
                tint(vec3(.015,.35,.54),vec3(.003,.015,.065)),deep);
  vec3 sea=base+spread*tint(vec3(.11,.13,.10),vec3(.03,.07,.09));
  if(p.y>.26) {
    float seabed=.565+.08*path+.03*(fold-.65);
    if(p.y>seabed) {
      vec2 sand=vec2(18.*x,7./(p.y-.27));
      float pool=focus(sand);
      vec3 sandColor=tint(vec3(.46,.81,.78),vec3(.015,.12,.22));
      sea=mix(sea,sandColor+tint(vec3(1.,.73,.44),vec3(.14,.55,.77))*pool,
        smoothstep(seabed,seabed+.10,p.y)*(.28+.72*path));
    }
    float pattern=noise(p*24.)+.36*noise(p*51.)+.19*noise(p*97.);
    float scale=min(.72,aspect);
    vec2 pt=vec2(x*.70/scale,p.y);
    // Procedural terraces curve away from the open channel.
    float ax=abs(pt.x);
    vec2 bank=vec2(abs(mod(ax+.08,.62)-.31)-.155,pt.y);
    float offset=noise(vec2(pt.x*4.,7.));
    sea=stone(sea,bank,vec2(0.,.64-.15*min(ax,1.)+.07*offset),vec2(.23,.19),.73,pattern);
    if (ax>.32){
      sea=stone(sea,pt,vec2(-.64,.71),vec2(.19,.12),.44,pattern);
      sea=stone(sea,pt,vec2(.58,.71),vec2(.17,.085),.55,pattern);
      sea=stone(sea,pt,vec2(.94,.77),vec2(.24,.165),.36,pattern);
    }
    sea=stone(sea,pt,vec2(-.16,.672),vec2(.11,.076),.51,pattern);
    sea=stone(sea,pt,vec2(.18,.65),vec2(.13,.1),.49,pattern);
    sea=stone(sea,pt,vec2(.028,.718),vec2(.083,.049),.12,pattern);
    sea=stone(sea,pt,vec2(-.087,.698),vec2(.041,.026),.18,pattern);
    sea=stone(sea,pt,vec2(-.36,.67),vec2(.19,.16),.23,pattern);
    sea=stone(sea,pt,vec2(.36,.647),vec2(.162,.154),.24,pattern);
    sea=stone(sea,pt,vec2(-.304,.77),vec2(.145,.115),.02,pattern);
    sea=stone(sea,pt,vec2(.279,.762),vec2(.158,.113),.03,pattern);
  }
  // Foreshortened wave facets at the underside of the waterline.
  vec3 mirror=mix(tint(vec3(.018,.39,.55),vec3(.01,.048,.18)),
    tint(vec3(.24,.85,.89),vec3(.08,.48,.75)),smoothstep(.26,1.23,n));
  mirror+=tint(vec3(.26,.23,.15),vec3(.085,.15,.28))*smoothstep(.77,.85,fold);
  mirror+=tint(vec3(.68,.24,.095),vec3(.32,.13,.36))*smoothstep(1.04,1.15,fold);
  mirror+=.35*exp(-facet*32.)*(.36+path);
  mirror=mix(mirror,tint(vec3(.01,.40,.51),vec3(.54,.85,1.)),.56*mask);
  sea=mix(sea,mirror,reflection);
  float angle=x/(.32+p.y)+.002*(fold-.7);
  float beams=noise(vec2(angle*18.+.3*t,.34*t))*noise(vec2(angle*43.,.72*t));
  float shafts=pow(beams,3.)+.16*noise(vec2(angle*14.,.37*t))+
    .37*exp(-abs(sin(angle*35.+1.6*sin(angle*23.)+.46*t))*14.)*
      noise(vec2(angle*9.,t*.64));
  vec3 glow=tint(vec3(1.,.97,.84),vec3(.38,.74,1.));
  sea+=glow*(shafts*1.16+.055)*spread*(1.-smoothstep(.12,.71,y));
  sea+=glow*exp(-abs(y)*240.)*.7;
  float fleck=abs(noise(w*vec2(3.,5.)+n*2.-t*.5)-.44);
  sea+=glow*reflection*exp(-fleck*28.)*smoothstep(.7,1.,fold)*.68;
  // A sparse, drifting grid of lens glints with a point core and four rays.
  vec2 grid=(p+vec2(.014*t,.018*t))*vec2(15.,25.);
  vec2 key=floor(grid);
  float seed=hash(key);
  vec2 f=(fract(grid)-.22-vec2(seed,hash(key+7.))*.56)*vec2(1.5,1.);
  f=mat2(.94,.34,-.34,.94)*f;
  float flash=pow(max(0.,sin(3.7*t+seed*215.)),6.);
  float star=exp(-length(f)*22.)*2.+exp(-min(abs(f.x),abs(f.y))*78.-length(f)*7.);
  sea+=glow*flash*star*(.035+4.8*reflection)*(.42+path);
  sea+=glow*impulse*.10;
  sea+=.031*(hash(gl_FragCoord.xy)-.5);
  gl_FragColor=vec4(sea,1.);
}`

// The mask is a texture, so the same moving surface that bends the rays
// refracts the type. Keep custom installation names intact.
function makeLabel(name: string) {
  const sheet = document.createElement('canvas')
  sheet.width = 2048
  sheet.height = 512
  const ctx = sheet.getContext('2d')
  if (!ctx) return null
  if (name === 'LMM API') {
    const word = new Path2D(
      'M140 105V400H311 M350 400V105L495 383L640 105V400 M724 400V105L869 383L1014 105V400 M1194 400L1322 105L1450 400 M1234 310H1410 M1519 400V105H1632C1776 105 1776 279 1632 279H1519 M1827 105V400'
    )
    ctx.lineJoin = 'round'
    ctx.lineWidth = 25
    ctx.translate(40, 0)
    ctx.stroke(word)
  } else {
    ctx.font = '300 364px system-ui, sans-serif'
    ctx.textAlign = 'center'
    ctx.fillText(name, 1024, 383, 1780)
  }
  return sheet
}

export function createTide(
  canvas: HTMLCanvasElement | null,
  name: string,
  refresh: () => void
) {
  if (!canvas) return null
  const gl = canvas.getContext('webgl', {
    alpha: true,
    premultipliedAlpha: false,
    antialias: false,
    depth: false,
    powerPreference: 'low-power',
  })
  if (!gl) return null
  const program = gl.createProgram()
  const buffer = gl.createBuffer()
  const texture = gl.createTexture()
  const release = () => {
    delete canvas.dataset.ready
    gl.deleteBuffer(buffer)
    gl.deleteTexture(texture)
    gl.deleteProgram(program)
  }
  const label = makeLabel(name)
  if (!program || !buffer || !texture || !label) {
    release()
    return null
  }
  for (const [type, source] of [
    [gl.VERTEX_SHADER, vertex],
    [gl.FRAGMENT_SHADER, fragment],
  ] as const) {
    const shader = gl.createShader(type)
    if (!shader) {
      release()
      return null
    }
    gl.shaderSource(shader, source)
    gl.compileShader(shader)
    gl.attachShader(program, shader)
    gl.deleteShader(shader)
  }
  gl.bindAttribLocation(program, 0, 'position')
  gl.linkProgram(program)
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
    release()
    return null
  }
  gl.useProgram(program)
  gl.bindBuffer(gl.ARRAY_BUFFER, buffer)
  gl.bufferData(
    gl.ARRAY_BUFFER,
    new Float32Array([-1, -1, 3, -1, -1, 3]),
    gl.STATIC_DRAW
  )
  gl.enableVertexAttribArray(0)
  gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0)
  gl.bindTexture(gl.TEXTURE_2D, texture)
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, label)
  gl.generateMipmap(gl.TEXTURE_2D)
  const uniform = (key: string) => gl.getUniformLocation(program, key)
  const clock = uniform('clock'),
    night = uniform('night'),
    ripple = uniform('ripple'),
    size = uniform('size'),
    glyph = uniform('label')
  const theme = () =>
    Number(document.documentElement.classList.contains('dark'))
  let blend = theme(),
    time = 2.74,
    impact = -10,
    x = 0,
    y = 0,
    lag = 0,
    lost = false
  let budget = 900000,
    slow = 0
  const loss = () => {
    lost = true
    delete canvas.dataset.ready
  }
  canvas.addEventListener('webglcontextlost', loss)
  refresh()
  return {
    pluck(clientX: number, clientY: number) {
      const rect = canvas.getBoundingClientRect()
      if (clientY < rect.top || !rect.height) return
      x = (clientX - rect.left - rect.width * 0.5) / rect.height
      y = (clientY - rect.top) / rect.height - 0.235
      impact = time
    },
    draw(elapsed: number, still: boolean, dirty: boolean) {
      if (lost) return
      lag += elapsed
      // Leave headroom for the UI and the interactive orbital sculpture.
      if (!dirty && !still && lag < 0.031) return
      if (elapsed < 0.04) slow = Math.max(0, slow - 1)
      if (!still && elapsed > 0.048 && ++slow >= 12 && budget > 310000) {
        budget = Math.max(310000, budget * 0.7)
        slow = 0
      }
      const w = canvas.clientWidth,
        h = canvas.clientHeight
      if (!w || !h) return
      const scale = Math.min(
        window.devicePixelRatio || 1,
        1.65,
        Math.sqrt(budget / (w * h))
      )
      const width = Math.max(1, Math.round(w * scale)),
        height = Math.max(1, Math.round(h * scale))
      if (canvas.width !== width || canvas.height !== height) {
        canvas.width = width
        canvas.height = height
        gl.viewport(0, 0, width, height)
      }
      if (!still) time += lag
      const target = theme()
      blend = still
        ? target
        : blend + (target - blend) * (1 - Math.exp(-lag * 8.5))
      gl.uniform1f(clock, time)
      gl.uniform1f(night, blend)
      gl.uniform2f(size, width, height)
      gl.uniform2f(
        glyph,
        Math.min(1, (1.42 * h) / w),
        Math.min(0.31, (0.34 * w) / h)
      )
      gl.uniform3f(ripple, x, y, Math.min(8, time - impact))
      gl.drawArrays(gl.TRIANGLES, 0, 3)
      if (!canvas.hasAttribute('data-ready')) canvas.dataset.ready = ''
      lag = 0
    },
    dispose() {
      canvas.removeEventListener('webglcontextlost', loss)
      release()
    },
  }
}
