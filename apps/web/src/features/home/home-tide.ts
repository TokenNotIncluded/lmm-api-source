/* Copyright (C) 2026 LIghtJUNction; SPDX-License-Identifier: AGPL-3.0-or-later */
// A single low-power surface. Type stays in the DOM, so it remains
// crisp and selectable regardless of the renderer's adaptive resolution.
const vertex = `attribute vec2 position;
varying vec2 uv;
void main(){ uv = position*.5+.5; gl_Position=vec4(position,0.,1.); }`
const fragment = `precision highp float;
uniform vec2 size;
uniform float clock, night;
uniform vec3 ripple;
varying vec2 uv;

float hash(vec2 p){
  vec3 q=fract(vec3(p.xyx)*vec3(.1031,.1030,.0973));
  q+=dot(q,q.yzx+33.33);
  return fract((q.x+q.y)*q.z);
}
float noise(vec2 p){
  vec2 i=floor(p), f=fract(p);
  f=f*f*(3.-2.*f);
  return mix(mix(hash(i),hash(i+vec2(1,0)),f.x),
             mix(hash(i+vec2(0,1)),hash(i+1.),f.x),f.y);
}
float wave(vec2 p){
  return noise(p)*.64+noise(p*2.13+clock*.18)*.26+noise(p*4.6-clock*.31)*.10;
}
float sq(float x){return x*x;}
vec3 tone(vec3 day,vec3 dusk){return mix(day,dusk,night);}

void main(){
  float t=clock;
  float aspect=size.x/size.y;
  vec2 p=vec2((uv.x-.5)*aspect,.78-uv.y);
  float x=p.x;
  float distanceFromTouch=length(p-ripple.xy);
  float delta=distanceFromTouch-ripple.z*.48;
  float echo=sin(67.*delta)*exp(-sq(delta*10.)-ripple.z*1.9);
  // Long waves carry the short ripples. The still air stays transparent.
  float swell=.009*sin(6.6*x+.67*t)+.006*sin(11.5*x-.85*t)
      +.019*(wave(vec2(x*8.+t*.21,t*.22))-.5)+.010*echo;
  float y=p.y-swell;
  if(y<-.004){gl_FragColor=vec4(0.);return;}

  float depth=clamp(y/.80,0.,1.);
  float beamX=x/(.64+y);
  float center=exp(-sq(beamX*1.78));
  float column=exp(-sq(beamX*.98));
  vec3 horizon=tone(vec3(.22,.65,.74),vec3(.043,.236,.38));
  vec3 deep=tone(vec3(.040,.30,.426),vec3(.008,.025,.072));
  vec3 light=tone(vec3(.92,.99,.99),vec3(.56,.84,1.));
  vec3 sea=mix(horizon,deep,smoothstep(-.06,.96,depth));
  // Diffuse shafts widen with depth. Avoid point flashes and hard seams.
  float bands=wave(vec2(beamX*11.+.10*t,.09*t))-.46;
  float rays=noise(vec2(beamX*34.+.23*t,.23*t))-.50;
  sea+=light*(.09*column+.17*center+bands*.25+rays*.054)
        *exp(-2.6*depth)*(.32+.68*column);
  sea+=light*.053*exp(-sq(beamX*5.))*exp(-3.*depth);
  // Foreshortened underside of the wave. High frequencies decay close to the waterline.
  if(y<.36){
    vec2 pos=vec2(x*5.,y*18.);
    float curl=wave(pos+vec2(-.23*t,.26*t));
    float slope=wave(pos*vec2(1.8,2.15)+1.8*curl+vec2(.29*t,.23*t));
    float caustic=wave(pos*vec2(3.7,4.5)+2.8*slope-t*.24);
    float edge=abs(caustic-.48);
    float strength=exp(-y*11.);
    float streak=exp(-edge*30.)*smoothstep(.42,.69,slope);
    float sheen=smoothstep(.38,.68,slope)*.65+streak*.56;
    vec3 surface=mix(tone(vec3(.10,.43,.57),vec3(.024,.104,.22)),
                     tone(vec3(.68,.9,.91),vec3(.15,.48,.64)),sheen);
    surface+=light*(.09+center*.37)*smoothstep(.33,.8,curl);
    surface+=light*streak*.28;
    sea=mix(sea,surface,strength*(1.-smoothstep(.21,.36,y)));
  }
  sea+=light*(.43+.18*noise(vec2(x*25.,t*.34)))*exp(-abs(y)*400.);
  sea+=light*echo*.11;
  sea+=(hash(gl_FragCoord.xy)-.5)/150.;
  gl_FragColor=vec4(sea,smoothstep(-.001,.001,y));
}`

export function createTide(
  canvas: HTMLCanvasElement,
  _name: string,
  refresh: () => void
) {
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
  const release = () => {
    delete canvas.dataset.ready
    gl.deleteBuffer(buffer)
    gl.deleteProgram(program)
  }
  if (!program || !buffer) {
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
  const uniform = (key: string) => gl.getUniformLocation(program, key)
  const clock = uniform('clock'),
    night = uniform('night'),
    ripple = uniform('ripple'),
    size = uniform('size')
  const theme = () =>
    Number(document.documentElement.classList.contains('dark'))
  let blend = theme(),
    time = 2.74,
    impact = -10,
    x = 0,
    y = 0,
    lag = 0
  let budget = 780000,
    slow = 0
  refresh()
  return {
    pluck(clientX: number, clientY: number) {
      const rect = canvas.getBoundingClientRect()
      if (clientY < rect.top || !rect.height) return
      x = (clientX - rect.left - rect.width * 0.5) / rect.height
      y = (clientY - rect.top) / rect.height - 0.22
      impact = time
    },
    draw(elapsed: number, still: boolean, dirty: boolean) {
      lag += elapsed
      // Reduce the frame rate only on devices that cannot sustain 60 fps.
      if (!dirty && !still && budget < 400000 && lag < 0.031) return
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
      gl.uniform3f(ripple, x, y, Math.min(8, time - impact))
      gl.drawArrays(gl.TRIANGLES, 0, 3)
      if (!canvas.hasAttribute('data-ready')) canvas.dataset.ready = 'true'
      lag = 0
    },
    dispose() {
      release()
    },
  }
}
