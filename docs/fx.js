/*
 * SplashCursor and SnowGlobe, ported from React to plain JavaScript for this page.
 * Original components: React Bits (https://reactbits.dev) by David Haz.
 * MIT + Commons Clause License Condition v1.0. Copyright (c) 2026 David Haz.
 * Permission is granted to use, copy, modify, merge, publish and distribute the Software as part of an
 * application, website or product, provided this notice is included. You may not sell, sublicense or
 * redistribute the components themselves, alone, in a bundle or as a ported version.
 * THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND.
 */
(function () {
  'use strict';

  // ---------------------------------------------------------------- SplashCursor
  const QUALITY = {
    low: { sim: 64, dye: 512, iterations: 10 },
    medium: { sim: 96, dye: 1024, iterations: 16 },
    high: { sim: 128, dye: 1440, iterations: 20 }
  };
  const BLOOM_RESOLUTION = 256;
  const BLOOM_ITERATIONS = 4;
  const BLOOM_THRESHOLD = 0.3;
  const BLOOM_KNEE = 0.7;

  const VERTEX = `#version 300 es
precision highp float;
in vec2 aPosition;
uniform vec2 texelSize;
out vec2 vUv;
out vec2 vL;
out vec2 vR;
out vec2 vT;
out vec2 vB;
void main() {
  vUv = aPosition * 0.5 + 0.5;
  vL = vUv - vec2(texelSize.x, 0.0);
  vR = vUv + vec2(texelSize.x, 0.0);
  vT = vUv + vec2(0.0, texelSize.y);
  vB = vUv - vec2(0.0, texelSize.y);
  gl_Position = vec4(aPosition, 0.0, 1.0);
}`;

  const HEADER = `#version 300 es
precision highp float;
precision highp sampler2D;
in vec2 vUv;
in vec2 vL;
in vec2 vR;
in vec2 vT;
in vec2 vB;
out vec4 outColor;
`;

  const SHADERS = {
    copy: `uniform sampler2D uTexture;
void main() {
  outColor = texture(uTexture, vUv);
}`,
    clear: `uniform sampler2D uTexture;
uniform float value;
void main() {
  outColor = value * texture(uTexture, vUv);
}`,
    splat: `uniform sampler2D uTarget;
uniform float aspectRatio;
uniform vec3 color;
uniform vec2 pointA;
uniform vec2 pointB;
uniform float radius;
void main() {
  vec2 scale = vec2(aspectRatio, 1.0);
  vec2 pa = (vUv - pointA) * scale;
  vec2 ba = (pointB - pointA) * scale;
  float h = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-9), 0.0, 1.0);
  vec2 d = pa - ba * h;
  vec3 base = texture(uTarget, vUv).xyz;
  outColor = vec4(base + exp(-dot(d, d) / radius) * color, 1.0);
}`,
    burst: `uniform sampler2D uTarget;
uniform float aspectRatio;
uniform vec2 point;
uniform float radius;
uniform float strength;
uniform float seed;
void main() {
  vec2 d = (vUv - point) * vec2(aspectRatio, 1.0);
  float distance = length(d);
  vec2 direction = d / max(distance, 0.00001);
  float angle = atan(d.y, d.x);
  float petals = 0.78 + 0.22 * sin(angle * 5.0 + seed) * sin(angle * 3.0 - seed * 1.7);
  vec2 twist = vec2(-direction.y, direction.x) * 0.3 * sin(angle * 4.0 + seed * 2.3);
  float falloff = exp(-dot(d, d) / radius) * distance / sqrt(radius);
  outColor = vec4(texture(uTarget, vUv).xy + (direction * petals + twist) * falloff * strength, 0.0, 1.0);
}`,
    crown: `uniform sampler2D uTarget;
uniform float aspectRatio;
uniform vec2 point;
uniform float radius;
uniform vec3 colorA;
uniform vec3 colorB;
uniform float seed;
void main() {
  vec2 d = (vUv - point) * vec2(aspectRatio, 1.0);
  vec3 ink = exp(-dot(d, d) / (radius * 0.45)) * colorA;
  for (int i = 0; i < 7; i++) {
    float index = float(i);
    float angle = seed + index * 0.8975979 + sin(seed * 3.0 + index * 1.9) * 0.35;
    float reach = sqrt(radius) * (0.75 + 0.45 * fract(sin(seed * 7.1 + index * 3.7) * 43.7));
    float drop = radius * (0.08 + 0.12 * fract(sin(seed * 2.9 + index * 5.3) * 31.9));
    vec2 q = d - vec2(cos(angle), sin(angle)) * reach;
    ink += exp(-dot(q, q) / drop) * mix(colorA, colorB, fract(index * 0.37 + 0.2));
  }
  outColor = vec4(texture(uTarget, vUv).xyz + ink, 1.0);
}`,
    advection: `uniform sampler2D uVelocity;
uniform sampler2D uSource;
uniform vec2 texelSize;
uniform float dt;
uniform float dissipation;
void main() {
  vec2 coord = vUv - dt * texture(uVelocity, vUv).xy * texelSize;
  outColor = texture(uSource, coord) / (1.0 + dissipation * dt);
}`,
    divergence: `uniform sampler2D uVelocity;
void main() {
  float L = texture(uVelocity, vL).x;
  float R = texture(uVelocity, vR).x;
  float T = texture(uVelocity, vT).y;
  float B = texture(uVelocity, vB).y;
  vec2 C = texture(uVelocity, vUv).xy;
  if (vL.x < 0.0) L = -C.x;
  if (vR.x > 1.0) R = -C.x;
  if (vT.y > 1.0) T = -C.y;
  if (vB.y < 0.0) B = -C.y;
  outColor = vec4(0.5 * (R - L + T - B), 0.0, 0.0, 1.0);
}`,
    curl: `uniform sampler2D uVelocity;
void main() {
  float L = texture(uVelocity, vL).y;
  float R = texture(uVelocity, vR).y;
  float T = texture(uVelocity, vT).x;
  float B = texture(uVelocity, vB).x;
  outColor = vec4(0.5 * (R - L - T + B), 0.0, 0.0, 1.0);
}`,
    vorticity: `uniform sampler2D uVelocity;
uniform sampler2D uCurl;
uniform float curl;
uniform float dt;
void main() {
  float L = texture(uCurl, vL).x;
  float R = texture(uCurl, vR).x;
  float T = texture(uCurl, vT).x;
  float B = texture(uCurl, vB).x;
  float C = texture(uCurl, vUv).x;
  vec2 force = 0.5 * vec2(abs(T) - abs(B), abs(R) - abs(L));
  force /= length(force) + 0.0001;
  force *= curl * C;
  force.y *= -1.0;
  vec2 velocity = texture(uVelocity, vUv).xy + force * dt;
  outColor = vec4(clamp(velocity, -1000.0, 1000.0), 0.0, 1.0);
}`,
    pressure: `uniform sampler2D uPressure;
uniform sampler2D uDivergence;
void main() {
  float L = texture(uPressure, vL).x;
  float R = texture(uPressure, vR).x;
  float T = texture(uPressure, vT).x;
  float B = texture(uPressure, vB).x;
  float divergence = texture(uDivergence, vUv).x;
  outColor = vec4((L + R + B + T - divergence) * 0.25, 0.0, 0.0, 1.0);
}`,
    gradient: `uniform sampler2D uPressure;
uniform sampler2D uVelocity;
void main() {
  float L = texture(uPressure, vL).x;
  float R = texture(uPressure, vR).x;
  float T = texture(uPressure, vT).x;
  float B = texture(uPressure, vB).x;
  vec2 velocity = texture(uVelocity, vUv).xy - vec2(R - L, T - B);
  outColor = vec4(velocity, 0.0, 1.0);
}`,
    prefilter: `uniform sampler2D uTexture;
uniform vec3 curve;
uniform float threshold;
void main() {
  vec3 c = texture(uTexture, vUv).rgb;
  float br = max(c.r, max(c.g, c.b));
  float rq = clamp(br - curve.x, 0.0, curve.y);
  rq = curve.z * rq * rq;
  c *= max(rq, br - threshold) / max(br, 0.0001);
  outColor = vec4(c, 0.0);
}`,
    blur: `uniform sampler2D uTexture;
uniform float intensity;
void main() {
  vec4 sum = texture(uTexture, vL) + texture(uTexture, vR) + texture(uTexture, vT) + texture(uTexture, vB);
  outColor = sum * 0.25 * intensity;
}`,
    display: `uniform sampler2D uTexture;
uniform sampler2D uBloom;
uniform vec2 texelSize;
uniform float shading;
uniform float bloom;
uniform float light;
float hash(vec2 p) {
  vec3 q = fract(vec3(p.xyx) * 0.1031);
  q += dot(q, q.yzx + 33.33);
  return fract((q.x + q.y) * q.z);
}
void main() {
  vec3 c = texture(uTexture, vUv).rgb;
  if (shading > 0.0) {
    float dx = length(texture(uTexture, vR).rgb) - length(texture(uTexture, vL).rgb);
    float dy = length(texture(uTexture, vT).rgb) - length(texture(uTexture, vB).rgb);
    vec3 n = normalize(vec3(dx, dy, length(texelSize)));
    c *= mix(1.0, clamp(n.z + 0.7, 0.7, 1.0), shading);
  }
  if (bloom > 0.0) {
    c += max(texture(uBloom, vUv).rgb, 0.0) * bloom;
  }
  c = max(c, 0.0);
  float peak = max(c.r, max(c.g, c.b));
  float grain = (hash(gl_FragCoord.xy) - 0.5) / 255.0 * smoothstep(0.0, 0.03, peak);
  if (light > 0.5) {
    vec3 transmit = exp(-2.4 * c);
    float low = min(transmit.r, min(transmit.g, transmit.b));
    float alpha = clamp(1.0 - low + grain, 0.0, 1.0);
    outColor = vec4(min(transmit - low, vec3(alpha)), alpha);
  } else {
    c = max(c + grain, 0.0);
    float alpha = clamp(max(c.r, max(c.g, c.b)), 0.0, 1.0);
    outColor = vec4(min(c, vec3(alpha)), alpha);
  }
}`
  };

  const clamp = (value, min, max) => Math.min(max, Math.max(min, value));

  const parseColor = value => {
    let hex = String(value).replace('#', '').trim();
    if (hex.length === 3) hex = [...hex].map(char => char + char).join('');
    const number = parseInt(hex.slice(0, 6), 16);
    if (Number.isNaN(number)) return [1, 1, 1];
    return [((number >> 16) & 255) / 255, ((number >> 8) & 255) / 255, (number & 255) / 255];
  };

  const hsv = (h, s, v) => {
    const i = Math.floor(h * 6);
    const f = h * 6 - i;
    const p = v * (1 - s);
    const q = v * (1 - f * s);
    const t = v * (1 - (1 - f) * s);
    const sector = ((i % 6) + 6) % 6;
    if (sector === 0) return [v, t, p];
    if (sector === 1) return [q, v, p];
    if (sector === 2) return [p, v, t];
    if (sector === 3) return [p, q, v];
    if (sector === 4) return [t, p, v];
    return [v, p, q];
  };

  /**
   * Full-screen fluid ink that follows the pointer. Returns { root, destroy, set(options) } or null without WebGL2.
   * Options as in the React component: colors, rainbow, colorSpeed, intensity, size, force, swirl, trail,
   * momentum, shading, glow, quality, clickSplash, intro, theme, zIndex.
   */
  function SplashCursor(options = {}) {
    const opts = Object.assign(
      {
        colors: ['#4f8cff', '#2dd4bf', '#ffd166'],
        rainbow: true,
        colorSpeed: 1,
        intensity: 1,
        size: 1,
        force: 1,
        swirl: 3,
        trail: 1,
        momentum: 1,
        shading: 1,
        glow: 0,
        quality: 'high',
        clickSplash: true,
        intro: true,
        theme: 'dark',
        zIndex: 50,
        onSplash: null
      },
      options
    );
    const toSettings = o => ({
      palette: (Array.isArray(o.colors) && o.colors.length ? o.colors : ['#ffffff']).map(parseColor),
      rainbow: o.rainbow,
      colorSpeed: Math.max(0, o.colorSpeed),
      intensity: Math.max(0, o.intensity),
      size: Math.max(0.05, o.size),
      force: Math.max(0, o.force),
      swirl: Math.max(0, o.swirl),
      trail: Math.max(0.05, o.trail),
      momentum: Math.max(0.05, o.momentum),
      shading: clamp(o.shading, 0, 1),
      glow: clamp(o.glow, 0, 1),
      quality: QUALITY[o.quality] ? o.quality : 'high',
      clickSplash: o.clickSplash,
      contained: false,
      light: o.theme === 'light'
    });
    const settingsRef = { current: toSettings(opts) };

    const root = document.createElement('div');
    root.className = 'splash-cursor';
    root.style.zIndex = String(opts.zIndex);
    root.setAttribute('aria-hidden', 'true');
    let canvas = document.createElement('canvas');
    canvas.className = 'splash-cursor__canvas';
    root.appendChild(canvas);
    document.body.appendChild(root);

    let introOnce = opts.intro;
    let dispose = null;

    const start = () => {
      const gl = canvas.getContext('webgl2', {
        alpha: true,
        premultipliedAlpha: true,
        antialias: false,
        depth: false,
        stencil: false,
        preserveDrawingBuffer: false
      });
      if (!gl) return false;
      gl.getExtension('EXT_color_buffer_float');
      gl.getExtension('EXT_color_buffer_half_float');
      const parallel = gl.getExtension('KHR_parallel_shader_compile');

      const renderable = (internal, format) => {
        const texture = gl.createTexture();
        gl.bindTexture(gl.TEXTURE_2D, texture);
        gl.texImage2D(gl.TEXTURE_2D, 0, internal, 4, 4, 0, format, gl.HALF_FLOAT, null);
        const fbo = gl.createFramebuffer();
        gl.bindFramebuffer(gl.FRAMEBUFFER, fbo);
        gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, texture, 0);
        const complete = gl.checkFramebufferStatus(gl.FRAMEBUFFER) === gl.FRAMEBUFFER_COMPLETE;
        gl.bindFramebuffer(gl.FRAMEBUFFER, null);
        gl.deleteFramebuffer(fbo);
        gl.deleteTexture(texture);
        return complete;
      };
      const rgba = { internal: gl.RGBA16F, format: gl.RGBA };
      if (!renderable(rgba.internal, rgba.format)) return false;
      const rg = renderable(gl.RG16F, gl.RG) ? { internal: gl.RG16F, format: gl.RG } : rgba;
      const r = renderable(gl.R16F, gl.RED) ? { internal: gl.R16F, format: gl.RED } : rg;

      const compile = (type, source) => {
        const shader = gl.createShader(type);
        gl.shaderSource(shader, source);
        gl.compileShader(shader);
        return shader;
      };
      const vertex = compile(gl.VERTEX_SHADER, VERTEX);
      const programs = {};
      Object.entries(SHADERS).forEach(([name, body]) => {
        const fragment = compile(gl.FRAGMENT_SHADER, HEADER + body);
        const program = gl.createProgram();
        gl.attachShader(program, vertex);
        gl.attachShader(program, fragment);
        gl.bindAttribLocation(program, 0, 'aPosition');
        gl.linkProgram(program);
        gl.deleteShader(fragment);
        programs[name] = { program, uniforms: {} };
      });
      gl.deleteShader(vertex);

      let ready = false;
      let broken = false;
      const complete = () =>
        !parallel ||
        Object.values(programs).every(item => gl.getProgramParameter(item.program, parallel.COMPLETION_STATUS_KHR));
      const finish = () => {
        if (!complete()) return false;
        Object.values(programs).forEach(item => {
          if (!gl.getProgramParameter(item.program, gl.LINK_STATUS)) broken = true;
          const count = gl.getProgramParameter(item.program, gl.ACTIVE_UNIFORMS);
          for (let i = 0; i < count; i++) {
            const info = gl.getActiveUniform(item.program, i);
            if (info) item.uniforms[info.name] = gl.getUniformLocation(item.program, info.name);
          }
        });
        ready = true;
        return true;
      };

      const buffer = gl.createBuffer();
      const vao = gl.createVertexArray();
      gl.bindVertexArray(vao);
      gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
      gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]), gl.STATIC_DRAW);
      gl.enableVertexAttribArray(0);
      gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);

      const targets = new Set();
      let disposed = false;
      let lost = false;

      const retire = () => {
        if (gl.isContextLost()) return;
        if (!ready && !complete()) {
          requestAnimationFrame(retire);
          return;
        }
        Object.values(programs).forEach(item => gl.deleteProgram(item.program));
      };
      const release = () => {
        if (gl.isContextLost()) return;
        targets.forEach(target => {
          gl.deleteFramebuffer(target.fbo);
          gl.deleteTexture(target.texture);
        });
        targets.clear();
        retire();
        gl.deleteBuffer(buffer);
        gl.deleteVertexArray(vao);
      };

      if (!parallel) finish();
      if (broken) {
        release();
        return false;
      }

      const use = name => {
        const item = programs[name];
        gl.useProgram(item.program);
        return item.uniforms;
      };
      const blit = target => {
        if (target) {
          gl.viewport(0, 0, target.width, target.height);
          gl.bindFramebuffer(gl.FRAMEBUFFER, target.fbo);
        } else {
          gl.viewport(0, 0, gl.drawingBufferWidth, gl.drawingBufferHeight);
          gl.bindFramebuffer(gl.FRAMEBUFFER, null);
        }
        gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
      };
      const createTarget = (width, height, format, filter) => {
        gl.activeTexture(gl.TEXTURE0);
        const texture = gl.createTexture();
        gl.bindTexture(gl.TEXTURE_2D, texture);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, filter);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, filter);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
        gl.texImage2D(gl.TEXTURE_2D, 0, format.internal, width, height, 0, format.format, gl.HALF_FLOAT, null);
        const fbo = gl.createFramebuffer();
        gl.bindFramebuffer(gl.FRAMEBUFFER, fbo);
        gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, texture, 0);
        gl.viewport(0, 0, width, height);
        gl.clearColor(0, 0, 0, 0);
        gl.clear(gl.COLOR_BUFFER_BIT);
        const target = {
          texture,
          fbo,
          width,
          height,
          texelX: 1 / width,
          texelY: 1 / height,
          attach: unit => {
            gl.activeTexture(gl.TEXTURE0 + unit);
            gl.bindTexture(gl.TEXTURE_2D, texture);
            return unit;
          }
        };
        targets.add(target);
        return target;
      };
      const destroyTarget = target => {
        if (!target) return;
        gl.deleteFramebuffer(target.fbo);
        gl.deleteTexture(target.texture);
        targets.delete(target);
      };
      const reshape = (target, width, height, format) => {
        gl.bindTexture(gl.TEXTURE_2D, target.texture);
        gl.texImage2D(gl.TEXTURE_2D, 0, format.internal, width, height, 0, format.format, gl.HALF_FLOAT, null);
        target.width = width;
        target.height = height;
        target.texelX = 1 / width;
        target.texelY = 1 / height;
      };
      const createDouble = (width, height, format, filter) => {
        const pair = {
          read: createTarget(width, height, format, filter),
          write: createTarget(width, height, format, filter),
          width,
          height,
          texelX: 1 / width,
          texelY: 1 / height,
          swap: () => {
            const current = pair.read;
            pair.read = pair.write;
            pair.write = current;
          }
        };
        return pair;
      };
      const resizeDouble = (pair, width, height, format, filter, keep) => {
        if (keep) {
          const next = createTarget(width, height, format, filter);
          const u = use('copy');
          gl.uniform1i(u.uTexture, pair.read.attach(0));
          blit(next);
          destroyTarget(pair.read);
          pair.read = next;
        } else {
          reshape(pair.read, width, height, format);
        }
        reshape(pair.write, width, height, format);
        pair.width = width;
        pair.height = height;
        pair.texelX = 1 / width;
        pair.texelY = 1 / height;
      };
      const resolution = base => {
        const width = gl.drawingBufferWidth;
        const height = gl.drawingBufferHeight;
        const aspect = Math.max(width, height) / Math.max(1, Math.min(width, height));
        const short = Math.round(base);
        const long = Math.round(base * aspect);
        return width > height ? { width: long, height: short } : { width: short, height: long };
      };
      const fit = () => {
        const ratio = Math.min(window.devicePixelRatio || 1, 2);
        const width = Math.max(1, Math.floor(canvas.clientWidth * ratio));
        const height = Math.max(1, Math.floor(canvas.clientHeight * ratio));
        if (canvas.width === width && canvas.height === height) return;
        canvas.width = width;
        canvas.height = height;
      };
      const sizes = () => {
        const q = QUALITY[settingsRef.current.quality];
        const shortSide = Math.min(gl.drawingBufferWidth, gl.drawingBufferHeight);
        return { sim: resolution(q.sim), ink: resolution(Math.max(q.sim, Math.min(q.dye, shortSide))) };
      };

      fit();
      const initial = sizes();
      const dye = createDouble(initial.ink.width, initial.ink.height, rgba, gl.LINEAR);
      const velocity = createDouble(initial.sim.width, initial.sim.height, rg, gl.LINEAR);
      const pressure = createDouble(initial.sim.width, initial.sim.height, r, gl.NEAREST);
      const divergence = createTarget(initial.sim.width, initial.sim.height, r, gl.NEAREST);
      const curl = createTarget(initial.sim.width, initial.sim.height, r, gl.NEAREST);
      let bloom = null;
      let bloomChain = [];

      const dropBloom = () => {
        destroyTarget(bloom);
        bloomChain.forEach(destroyTarget);
        bloom = null;
        bloomChain = [];
      };
      const ensureBloom = () => {
        if (bloom) return bloom;
        const size = resolution(BLOOM_RESOLUTION);
        const created = createTarget(size.width, size.height, rgba, gl.LINEAR);
        for (let i = 0; i < BLOOM_ITERATIONS; i++) {
          const width = size.width >> (i + 1);
          const height = size.height >> (i + 1);
          if (width < 2 || height < 2) break;
          bloomChain.push(createTarget(width, height, rgba, gl.LINEAR));
        }
        bloom = created;
        return created;
      };
      const resize = () => {
        fit();
        const next = sizes();
        if (dye.width !== next.ink.width || dye.height !== next.ink.height) {
          resizeDouble(dye, next.ink.width, next.ink.height, rgba, gl.LINEAR, true);
        }
        if (velocity.width !== next.sim.width || velocity.height !== next.sim.height) {
          resizeDouble(velocity, next.sim.width, next.sim.height, rg, gl.LINEAR, true);
          resizeDouble(pressure, next.sim.width, next.sim.height, r, gl.NEAREST, false);
          reshape(divergence, next.sim.width, next.sim.height, r);
          reshape(curl, next.sim.width, next.sim.height, r);
        }
        const glowSize = resolution(BLOOM_RESOLUTION);
        if (bloom && (bloom.width !== glowSize.width || bloom.height !== glowSize.height)) dropBloom();
      };
      const radiusFor = scale => {
        const aspect = canvas.width / canvas.height;
        return ((0.2 * settingsRef.current.size * scale) / 100) * (aspect > 1 ? aspect : 1);
      };
      const splat = (ax, ay, bx, by, vx, vy, color, radius) => {
        const u = use('splat');
        gl.uniform1i(u.uTarget, velocity.read.attach(0));
        gl.uniform1f(u.aspectRatio, canvas.width / canvas.height);
        gl.uniform2f(u.pointA, ax, ay);
        gl.uniform2f(u.pointB, bx, by);
        gl.uniform3f(u.color, vx, vy, 0);
        gl.uniform1f(u.radius, radius);
        blit(velocity.write);
        velocity.swap();
        gl.uniform1i(u.uTarget, dye.read.attach(0));
        gl.uniform3f(u.color, color[0], color[1], color[2]);
        blit(dye.write);
        dye.swap();
      };
      const colorAt = (offset, now) => {
        const s = settingsRef.current;
        const phase = (((offset + (now / 1000) * s.colorSpeed * 0.6) % 1) + 1) % 1;
        if (s.rainbow) return hsv(phase, 1, 1);
        const palette = s.palette;
        if (palette.length === 1) return palette[0];
        const position = phase * palette.length;
        const from = palette[Math.floor(position) % palette.length];
        const to = palette[(Math.floor(position) + 1) % palette.length];
        const t = position - Math.floor(position);
        const blend = t * t * (3 - 2 * t);
        return [
          from[0] + (to[0] - from[0]) * blend,
          from[1] + (to[1] - from[1]) * blend,
          from[2] + (to[2] - from[2]) * blend
        ];
      };
      const inkFor = (color, amount) =>
        color.map(channel => (settingsRef.current.light ? 1 - channel : channel) * amount);

      const flush = (pointer, dt, now) => {
        const s = settingsRef.current;
        const aspect = canvas.width / canvas.height;
        const length = Math.hypot((pointer.x - pointer.px) * aspect, pointer.y - pointer.py);
        if (length > 0.35) {
          pointer.px = pointer.x;
          pointer.py = pointer.y;
          return;
        }
        let dx = pointer.x - pointer.px;
        let dy = pointer.y - pointer.py;
        if (aspect < 1) dx *= aspect;
        else dy /= aspect;
        const radius = radiusFor(1);
        const spread = 1 + length / (1.77 * Math.sqrt(radius));
        const push = (6000 * s.force) / Math.sqrt(spread);
        const amount = (0.15 * s.intensity * Math.min(dt * 60, 1)) / Math.sqrt(spread);
        const color = inkFor(colorAt(pointer.offset, now), amount);
        splat(pointer.px, pointer.py, pointer.x, pointer.y, dx * push, dy * push, color, radius);
        pointer.px = pointer.x;
        pointer.py = pointer.y;
      };
      const burst = (x, y, now) => {
        const s = settingsRef.current;
        const seed = Math.random() * Math.PI * 2;
        const aspect = canvas.width / canvas.height;
        let u = use('burst');
        gl.uniform1i(u.uTarget, velocity.read.attach(0));
        gl.uniform1f(u.aspectRatio, aspect);
        gl.uniform2f(u.point, x, y);
        gl.uniform1f(u.radius, radiusFor(3));
        gl.uniform1f(u.strength, 1100 * s.force);
        gl.uniform1f(u.seed, seed);
        blit(velocity.write);
        velocity.swap();
        const offset = Math.random();
        const amount = 1.6 * s.intensity;
        const first = inkFor(colorAt(offset, now), amount);
        const second = inkFor(colorAt(offset + 0.3, now), amount);
        u = use('crown');
        gl.uniform1i(u.uTarget, dye.read.attach(0));
        gl.uniform1f(u.aspectRatio, aspect);
        gl.uniform2f(u.point, x, y);
        gl.uniform1f(u.radius, radiusFor(1.6));
        gl.uniform3f(u.colorA, first[0], first[1], first[2]);
        gl.uniform3f(u.colorB, second[0], second[1], second[2]);
        gl.uniform1f(u.seed, seed);
        blit(dye.write);
        dye.swap();
      };
      const step = dt => {
        const s = settingsRef.current;
        const iterations = QUALITY[s.quality].iterations;
        gl.disable(gl.BLEND);

        let u = use('curl');
        gl.uniform2f(u.texelSize, velocity.texelX, velocity.texelY);
        gl.uniform1i(u.uVelocity, velocity.read.attach(0));
        blit(curl);

        u = use('vorticity');
        gl.uniform2f(u.texelSize, velocity.texelX, velocity.texelY);
        gl.uniform1i(u.uVelocity, velocity.read.attach(0));
        gl.uniform1i(u.uCurl, curl.attach(1));
        gl.uniform1f(u.curl, s.swirl);
        gl.uniform1f(u.dt, dt);
        blit(velocity.write);
        velocity.swap();

        u = use('divergence');
        gl.uniform2f(u.texelSize, velocity.texelX, velocity.texelY);
        gl.uniform1i(u.uVelocity, velocity.read.attach(0));
        blit(divergence);

        u = use('clear');
        gl.uniform1i(u.uTexture, pressure.read.attach(0));
        gl.uniform1f(u.value, 0.1);
        blit(pressure.write);
        pressure.swap();

        u = use('pressure');
        gl.uniform2f(u.texelSize, velocity.texelX, velocity.texelY);
        gl.uniform1i(u.uDivergence, divergence.attach(0));
        for (let i = 0; i < iterations; i++) {
          gl.uniform1i(u.uPressure, pressure.read.attach(1));
          blit(pressure.write);
          pressure.swap();
        }

        u = use('gradient');
        gl.uniform2f(u.texelSize, velocity.texelX, velocity.texelY);
        gl.uniform1i(u.uPressure, pressure.read.attach(0));
        gl.uniform1i(u.uVelocity, velocity.read.attach(1));
        blit(velocity.write);
        velocity.swap();

        u = use('advection');
        gl.uniform2f(u.texelSize, velocity.texelX, velocity.texelY);
        gl.uniform1i(u.uVelocity, velocity.read.attach(0));
        gl.uniform1i(u.uSource, velocity.read.attach(0));
        gl.uniform1f(u.dt, dt);
        gl.uniform1f(u.dissipation, 2 / s.momentum);
        blit(velocity.write);
        velocity.swap();

        gl.uniform1i(u.uVelocity, velocity.read.attach(0));
        gl.uniform1i(u.uSource, dye.read.attach(1));
        gl.uniform1f(u.dissipation, 3.5 / s.trail);
        blit(dye.write);
        dye.swap();
      };
      const applyBloom = amount => {
        const base = ensureBloom();
        if (!bloomChain.length) return;
        gl.disable(gl.BLEND);
        let u = use('prefilter');
        const knee = BLOOM_THRESHOLD * BLOOM_KNEE + 0.0001;
        gl.uniform3f(u.curve, BLOOM_THRESHOLD - knee, knee * 2, 0.25 / knee);
        gl.uniform1f(u.threshold, BLOOM_THRESHOLD);
        gl.uniform1i(u.uTexture, dye.read.attach(0));
        blit(base);
        u = use('blur');
        gl.uniform1f(u.intensity, 1);
        let last = base;
        bloomChain.forEach(target => {
          gl.uniform2f(u.texelSize, last.texelX, last.texelY);
          gl.uniform1i(u.uTexture, last.attach(0));
          blit(target);
          last = target;
        });
        gl.blendFunc(gl.ONE, gl.ONE);
        gl.enable(gl.BLEND);
        for (let i = bloomChain.length - 2; i >= 0; i--) {
          const target = bloomChain[i];
          gl.uniform2f(u.texelSize, last.texelX, last.texelY);
          gl.uniform1i(u.uTexture, last.attach(0));
          blit(target);
          last = target;
        }
        gl.disable(gl.BLEND);
        gl.uniform1f(u.intensity, amount);
        gl.uniform2f(u.texelSize, last.texelX, last.texelY);
        gl.uniform1i(u.uTexture, last.attach(0));
        blit(base);
      };
      const render = () => {
        const s = settingsRef.current;
        if (s.glow > 0) applyBloom(2 * s.glow);
        gl.disable(gl.BLEND);
        const u = use('display');
        gl.uniform2f(u.texelSize, 1 / gl.drawingBufferWidth, 1 / gl.drawingBufferHeight);
        gl.uniform1i(u.uTexture, dye.read.attach(0));
        gl.uniform1i(u.uBloom, (bloom ?? dye.read).attach(1));
        gl.uniform1f(u.shading, s.shading);
        gl.uniform1f(u.bloom, s.glow > 0 ? 1 : 0);
        gl.uniform1f(u.light, s.light ? 1 : 0);
        blit(null);
      };
      const clearScreen = () => {
        gl.bindFramebuffer(gl.FRAMEBUFFER, null);
        gl.viewport(0, 0, gl.drawingBufferWidth, gl.drawingBufferHeight);
        gl.clearColor(0, 0, 0, 0);
        gl.clear(gl.COLOR_BUFFER_BIT);
      };

      const pointers = new Map();
      const bursts = [];
      const reduced = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false;
      const introPointer = { x: 0, y: 0, px: 0, py: 0, ready: false, moved: false, offset: Math.random() };
      let introStart = introOnce && !reduced ? performance.now() + 150 : -1;
      introOnce = false;
      let raf = 0;
      let last = 0;
      let lastActivity = performance.now();

      const advanceIntro = now => {
        if (introStart < 0) return;
        const progress = (now - introStart) / 1100;
        if (progress < 0) return;
        const t = Math.min(progress, 1);
        const eased = t * t * (3 - 2 * t);
        const x = 0.2 + 0.6 * eased;
        const y = 0.5 + 0.12 * Math.sin(eased * Math.PI * 2);
        if (!introPointer.ready) {
          introPointer.x = introPointer.px = x;
          introPointer.y = introPointer.py = y;
          introPointer.ready = true;
        } else {
          introPointer.x = x;
          introPointer.y = y;
          introPointer.moved = true;
        }
        if (t >= 1) introStart = -1;
        lastActivity = now;
      };
      const hold = () => {
        const now = performance.now();
        if (introStart >= 0) introStart = now + 150;
        last = now;
        lastActivity = now;
        pointers.forEach(pointer => {
          pointer.px = pointer.x;
          pointer.py = pointer.y;
          pointer.moved = false;
        });
      };
      const frame = now => {
        raf = 0;
        if (disposed || lost) return;
        if (!ready) {
          if (gl.isContextLost()) return;
          if (!finish()) {
            hold();
            raf = requestAnimationFrame(frame);
            return;
          }
          if (broken) {
            stop();
            return;
          }
        }
        const s = settingsRef.current;
        const dt = clamp((now - last) / 1000, 0, 1 / 60);
        last = now;
        resize();
        advanceIntro(now);
        if (introPointer.moved) {
          introPointer.moved = false;
          flush(introPointer, dt, now);
        }
        pointers.forEach(pointer => {
          if (!pointer.moved) return;
          pointer.moved = false;
          flush(pointer, dt, now);
        });
        bursts.splice(0).forEach(point => burst(point.x, point.y, now));
        step(dt);
        render();
        const quiet = (2.2 * s.trail + 0.4) * 1000;
        if (introStart >= 0 || now - lastActivity < quiet) raf = requestAnimationFrame(frame);
        else clearScreen();
      };
      const wake = () => {
        lastActivity = performance.now();
        if (raf || disposed || lost) return;
        last = performance.now();
        raf = requestAnimationFrame(frame);
      };
      const locate = (clientX, clientY) => {
        const rect = canvas.getBoundingClientRect();
        if (!rect.width || !rect.height) return null;
        const x = (clientX - rect.left) / rect.width;
        const y = 1 - (clientY - rect.top) / rect.height;
        return { x, y };
      };
      const track = (id, clientX, clientY) => {
        const point = locate(clientX, clientY);
        let pointer = pointers.get(id);
        if (!point) {
          if (pointer) pointer.ready = false;
          return;
        }
        if (!pointer) {
          pointer = { x: 0, y: 0, px: 0, py: 0, ready: false, moved: false, offset: Math.random() };
          pointers.set(id, pointer);
        }
        if (!pointer.ready) {
          pointer.x = pointer.px = point.x;
          pointer.y = pointer.py = point.y;
          pointer.ready = true;
          return;
        }
        pointer.x = point.x;
        pointer.y = point.y;
        pointer.moved = true;
        wake();
      };
      const press = (clientX, clientY, event) => {
        if (!settingsRef.current.clickSplash) return;
        const point = locate(clientX, clientY);
        if (!point) return;
        bursts.push(point);
        wake();
        if (typeof opts.onSplash === 'function') opts.onSplash(event);
      };

      const onPointerMove = event => {
        if (event.pointerType !== 'touch') track(`p${event.pointerId}`, event.clientX, event.clientY);
      };
      const onPointerDown = event => {
        if (event.pointerType !== 'touch') press(event.clientX, event.clientY, event);
      };
      const onTouchStart = event => {
        Array.from(event.changedTouches).forEach(touch => {
          pointers.delete(`t${touch.identifier}`);
          track(`t${touch.identifier}`, touch.clientX, touch.clientY);
          press(touch.clientX, touch.clientY, event);
        });
      };
      const onTouchMove = event => {
        Array.from(event.changedTouches).forEach(touch => track(`t${touch.identifier}`, touch.clientX, touch.clientY));
      };
      const onTouchEnd = event => {
        Array.from(event.changedTouches).forEach(touch => pointers.delete(`t${touch.identifier}`));
      };
      const onLeave = () => {
        pointers.forEach(pointer => {
          pointer.ready = false;
        });
      };
      const onLost = event => {
        event.preventDefault();
        lost = true;
        cancelAnimationFrame(raf);
        raf = 0;
      };
      const onRestored = () => {
        // A fresh canvas and a fresh simulation, like the React component's re-render.
        stop();
        const fresh = document.createElement('canvas');
        fresh.className = 'splash-cursor__canvas';
        root.replaceChild(fresh, canvas);
        canvas = fresh;
        start();
      };

      window.addEventListener('pointermove', onPointerMove, { passive: true });
      window.addEventListener('pointerdown', onPointerDown, { passive: true });
      window.addEventListener('touchstart', onTouchStart, { passive: true });
      window.addEventListener('touchmove', onTouchMove, { passive: true });
      window.addEventListener('touchend', onTouchEnd, { passive: true });
      window.addEventListener('touchcancel', onTouchEnd, { passive: true });
      document.documentElement.addEventListener('pointerleave', onLeave);
      canvas.addEventListener('webglcontextlost', onLost);
      canvas.addEventListener('webglcontextrestored', onRestored);

      const stop = () => {
        if (disposed) return;
        disposed = true;
        cancelAnimationFrame(raf);
        window.removeEventListener('pointermove', onPointerMove);
        window.removeEventListener('pointerdown', onPointerDown);
        window.removeEventListener('touchstart', onTouchStart);
        window.removeEventListener('touchmove', onTouchMove);
        window.removeEventListener('touchend', onTouchEnd);
        window.removeEventListener('touchcancel', onTouchEnd);
        document.documentElement.removeEventListener('pointerleave', onLeave);
        canvas.removeEventListener('webglcontextlost', onLost);
        canvas.removeEventListener('webglcontextrestored', onRestored);
        release();
      };
      dispose = stop;

      if (ready) resize();
      if (introStart >= 0) wake();
      return true;
    };

    if (!start()) {
      root.remove();
      return null;
    }
    return {
      root,
      set(next) {
        Object.assign(opts, next);
        settingsRef.current = toSettings(opts);
      },
      destroy() {
        if (dispose) dispose();
        root.remove();
      }
    };
  }

  // ---------------------------------------------------------------- SnowGlobe
  const PILE = 48;
  const PILE_MAX = 0.4;
  const PILE_VOLUME = 0.045;
  const GLASS_IOR = 1.5;

  const FULLSCREEN = `#version 300 es
const vec2 corners[3] = vec2[3](vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
void main() {
  gl_Position = vec4(corners[gl_VertexID], 0.0, 1.0);
}`;

  const INTERIOR = `#version 300 es
precision highp float;
out vec4 outColor;
uniform float uRatio;
uniform vec3 uCam;
uniform vec3 uCenter;
uniform float uR;
uniform float uRi;
uniform float uIor;
uniform float uAber;
uniform mat3 uTilt;
uniform sampler2D uImage;
uniform vec2 uImageScale;
uniform float uImageOn;
uniform sampler2D uPile;
uniform vec3 uLight;
uniform float uDay;

const float PILE_MAX = ${PILE_MAX.toFixed(2)};

float hash(vec2 p) {
  p = fract(p * vec2(123.34, 456.21));
  p += dot(p, p + 45.32);
  return fract(p.x * p.y);
}

vec2 hitSphere(vec3 ro, vec3 rd, vec3 c, float r) {
  vec3 oc = ro - c;
  float b = dot(oc, rd);
  float h = b * b - (dot(oc, oc) - r * r);
  if (h < 0.0) return vec2(-1.0);
  h = sqrt(h);
  return vec2(-b - h, -b + h);
}

float floorY(vec2 xz) {
  return -sqrt(max(0.0, 1.0 - dot(xz, xz)));
}

float pileAt(vec2 xz) {
  return texture(uPile, xz * 0.5 + 0.5).r;
}

float above(vec3 p) {
  if (dot(p.xz, p.xz) > 0.62) return 1.0;
  float h = pileAt(p.xz);
  if (h < 0.014) return 1.0;
  return p.y - (floorY(p.xz) + h);
}

bool enter(vec2 w, float n, out vec3 E, out vec3 D) {
  vec3 rd = normalize(vec3(w, 0.0) - uCam);
  vec2 t = hitSphere(uCam, rd, uCenter, uR);
  if (t.x < 0.0) return false;
  vec3 p1 = uCam + rd * t.x;
  vec3 t1 = refract(rd, (p1 - uCenter) / uR, 1.0 / ${GLASS_IOR.toFixed(2)});
  vec2 s = hitSphere(p1, t1, uCenter, uRi);
  if (s.x < 0.0) return false;
  vec3 p2 = p1 + t1 * s.x;
  vec3 t2 = refract(t1, (p2 - uCenter) / uRi, ${GLASS_IOR.toFixed(2)} / n);
  if (dot(t2, t2) < 0.5) return false;
  E = (p2 - uCenter) / uRi;
  D = normalize(t2);
  return true;
}

vec3 backWall(vec3 h) {
  vec3 q = uTilt * h;
  vec3 c;
  if (uImageOn > 0.5) {
    vec2 uv = q.xy * 1.25 * uImageScale + vec2(0.5, 0.56);
    c = texture(uImage, uv).rgb;
    float over = smoothstep(0.84, 1.0, uv.y);
    float under = smoothstep(0.14, -0.02, uv.y);
    vec3 sky = textureLod(uImage, vec2(uv.x, 0.94), 6.0).rgb;
    vec3 ground = textureLod(uImage, vec2(uv.x, 0.03), 5.5).rgb;
    c = mix(c, sky, over);
    c = mix(c, ground, under) * 0.9;
  } else {
    c = mix(vec3(0.16, 0.18, 0.24), vec3(0.42, 0.5, 0.64), q.y * 0.5 + 0.5);
  }
  float curve = smoothstep(-0.15, 0.85, -h.z);
  return c * mix(0.62, 1.0, curve);
}

vec3 snowAt(vec3 p, vec3 dir) {
  float e = 0.025;
  float s0 = floorY(p.xz) + pileAt(p.xz);
  float fx = (floorY(p.xz + vec2(e, 0.0)) + pileAt(p.xz + vec2(e, 0.0)) - s0) / e;
  float fz = (floorY(p.xz + vec2(0.0, e)) + pileAt(p.xz + vec2(0.0, e)) - s0) / e;
  vec3 n = normalize(vec3(-fx, 1.0, -fz));
  vec3 L = normalize(uLight);
  float diff = clamp(dot(n, L) * 0.55 + 0.45, 0.0, 1.0);
  vec3 col = mix(vec3(0.74, 0.8, 0.9), vec3(1.06, 1.05, 1.03), diff);
  float grain = hash(floor(p.xz * 180.0));
  col *= 0.93 + 0.07 * grain;
  float glint = step(0.982, grain) * pow(max(dot(reflect(dir, n), L), 0.0), 6.0) * 1.6;
  return col * 0.94 + glint;
}

void main() {
  vec2 w = gl_FragCoord.xy / uRatio;
  vec3 E;
  vec3 D;
  if (!enter(w, uIor, E, D)) {
    outColor = vec4(0.0);
    return;
  }
  float tb = -2.0 * dot(E, D);
  vec3 H = E + D * tb;
  float topY = -1.0 + PILE_MAX + 0.03;
  bool snow = false;
  vec3 col = vec3(0.0);
  if (above(E) < 0.0) {
    col = snowAt(E, D);
    snow = true;
  } else if (min(E.y, H.y) < topY) {
    float prevT = 0.0;
    for (int i = 1; i <= 32; i++) {
      float t = tb * float(i) / 32.0;
      vec3 p = E + D * t;
      if (p.y < topY && above(p) < 0.0) {
        float a = prevT;
        float b = t;
        for (int k = 0; k < 6; k++) {
          float m = (a + b) * 0.5;
          if (above(E + D * m) < 0.0) b = m;
          else a = m;
        }
        col = snowAt(E + D * b, D);
        snow = true;
        break;
      }
      prevT = t;
    }
  }
  if (snow) {
    outColor = vec4(min(col, vec3(1.0)), 1.0);
    return;
  }
  {
    vec3 g = backWall(H);
    col = g;
    if (uAber > 0.0) {
      vec3 Er;
      vec3 Dr;
      vec3 Eb;
      vec3 Db;
      float spread = uAber * 0.018;
      if (enter(w, uIor - spread, Er, Dr)) col.r = backWall(Er + Dr * (-2.0 * dot(Er, Dr))).r;
      if (enter(w, uIor + spread, Eb, Db)) col.b = backWall(Eb + Db * (-2.0 * dot(Eb, Db))).b;
    }
  }
  col *= mix(1.0, 0.9, clamp(tb * 0.45, 0.0, 1.0));
  outColor = vec4(col, 1.0);
}`;

  const FLAKE_VERT = `#version 300 es
in vec3 aLocal;
in vec3 aInfo;
uniform vec2 uView;
uniform float uRatio;
uniform vec3 uCam;
uniform vec3 uCenter;
uniform float uR;
uniform float uScale;
uniform float uIor;
out float vAlpha;
out float vSoft;
void main() {
  vec3 X = uCenter + aLocal * uScale;
  vec3 e = uCam - uCenter;
  float dist = length(e);
  vec3 e1 = e / dist;
  vec3 v = X - uCenter;
  float a = dot(v, e1);
  vec3 bv = v - e1 * a;
  float b = length(bv);
  vec3 e2 = b > 1e-5 ? bv / b : vec3(1.0, 0.0, 0.0);
  float lo = 0.0;
  float hi = acos(min(1.0, uR / dist)) - 1e-4;
  float eta = 1.0 / uIor;
  for (int it = 0; it < 18; it++) {
    float mid = 0.5 * (lo + hi);
    vec2 n = vec2(cos(mid), sin(mid));
    vec2 S = uR * n;
    vec2 i2 = normalize(S - vec2(dist, 0.0));
    float cosi = -dot(i2, n);
    float k = 1.0 - eta * eta * (1.0 - cosi * cosi);
    float g = 1.0;
    if (k >= 0.0) {
      vec2 t = eta * i2 + (eta * cosi - sqrt(k)) * n;
      g = t.x * (b - S.y) - t.y * (a - S.x);
    }
    if (g < 0.0) lo = mid;
    else hi = mid;
  }
  float phi = 0.5 * (lo + hi);
  vec3 P = uCenter + e1 * uR * cos(phi) + e2 * uR * sin(phi);
  float f = uCam.z / (uCam.z - P.z);
  vec2 screen = uCam.xy + (P.xy - uCam.xy) * f;
  gl_Position = vec4(screen / uView * 2.0 - 1.0, 0.0, 1.0);
  float px = aInfo.x * uRatio;
  gl_PointSize = max(1.0, px);
  vAlpha = aInfo.y * min(1.0, px * px);
  vSoft = aInfo.z;
}`;

  const FLAKE_FRAG = `#version 300 es
precision highp float;
in float vAlpha;
in float vSoft;
out vec4 outColor;
void main() {
  float d = length(gl_PointCoord - 0.5) * 2.0;
  float a = (1.0 - smoothstep(1.0 - vSoft, 1.0, d)) * vAlpha;
  outColor = vec4(vec3(0.97, 0.98, 1.0) * a, a);
}`;

  const COMPOSITE = `#version 300 es
precision highp float;
out vec4 outColor;
uniform sampler2D uInterior;
uniform vec2 uView;
uniform float uRatio;
uniform vec3 uCam;
uniform vec3 uCenter;
uniform float uR;
uniform float uReflection;
uniform float uShadow;
uniform float uDay;
uniform float uFade;

vec3 studio(vec3 d) {
  vec2 a = vec2(atan(d.x, d.z), d.y);
  float dome = smoothstep(-0.2, 1.0, d.y) * 0.06 + smoothstep(0.0, 1.0, d.z) * 0.03;
  return vec3(dome) * mix(1.0, 4.0, uDay);
}

vec4 lightOf(vec3 c) {
  c = c / (1.0 + c * 0.25);
  float a = clamp(max(c.r, max(c.g, c.b)), 0.0, 1.0);
  return vec4(min(c, vec3(a)), a);
}

vec4 floorAt(vec2 w) {
  vec2 sc = uCenter.xy + vec2(uR * 0.1, -uR * 1.03);
  vec2 rr = vec2(uR * 0.92, uR * 0.15);
  float e = length((w - sc) / rr);
  float dark = (1.0 - smoothstep(0.15, 1.05, e)) * 0.5 + (1.0 - smoothstep(0.0, 0.45, e)) * 0.3;
  vec2 cc = sc + vec2(uR * 0.16, uR * 0.025);
  float ce = length((w - cc) / (rr * vec2(0.4, 0.45)));
  float caustic = exp(-ce * ce * 2.6);
  float alpha = dark * uShadow * mix(0.75, 0.32, uDay);
  vec3 glow = vec3(1.0, 0.97, 0.9) * caustic * uShadow * mix(0.32, 0.5, uDay);
  alpha = alpha * (1.0 - caustic * 0.8) + max(glow.r, max(glow.g, glow.b));
  return vec4(min(glow, vec3(alpha)), alpha);
}

void main() {
  vec2 w = gl_FragCoord.xy / uRatio;
  vec3 rd = normalize(vec3(w, 0.0) - uCam);
  vec3 oc = uCam - uCenter;
  float b = dot(oc, rd);
  float c2 = dot(oc, oc) - b * b;
  float miss = sqrt(max(c2, 0.0)) - uR;
  float px = length(oc) / uCam.z / uRatio;
  float cover = clamp(0.5 - miss / px, 0.0, 1.0);
  vec4 outside = floorAt(w);
  if (cover <= 0.0) {
    outColor = outside * uFade;
    return;
  }
  float t0 = -b - sqrt(max(uR * uR - c2, 0.0));
  vec3 P = uCam + rd * t0;
  vec3 n = normalize(P - uCenter);
  float cosi = clamp(-dot(rd, n), 0.0, 1.0);
  float fresnel = 0.04 + 0.96 * pow(1.0 - cosi, 5.0);
  vec4 inner = texture(uInterior, gl_FragCoord.xy / (uView * uRatio));

  vec4 glass = inner * (1.0 - fresnel);
  float shell = (1.0 - inner.a) * 0.18;
  glass += vec4(vec3(mix(0.02, 0.85, uDay)) * shell, shell) * (1.0 - glass.a);
  float edge = 1.0 - smoothstep(0.0, 0.22, cosi);
  vec3 edgeCol = mix(vec3(0.7, 0.75, 0.85), vec3(0.12, 0.13, 0.16), uDay);
  glass = mix(glass, vec4(edgeCol * 0.55, 0.55), edge * 0.5);

  vec4 refl = lightOf(studio(reflect(rd, n)) * uReflection * fresnel);
  glass = refl + glass * (1.0 - refl.a);
  vec2 facing = normalize(vec2(-0.42, 0.55));
  float rim = pow(1.0 - cosi, 3.0) * (0.25 + 0.75 * abs(dot(normalize(n.xy + 1e-5), facing))) * 0.5 * uReflection;
  rim *= smoothstep(0.0, 0.08, cosi);
  glass = vec4(vec3(rim), rim) + glass * (1.0 - rim);

  outColor = mix(outside, glass, cover) * uFade;
}`;

  const glCompile = (gl, type, source) => {
    const shader = gl.createShader(type);
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    return shader;
  };
  const glLink = (gl, vertex, fragment, attributes = []) => {
    const program = gl.createProgram();
    gl.attachShader(program, glCompile(gl, gl.VERTEX_SHADER, vertex));
    gl.attachShader(program, glCompile(gl, gl.FRAGMENT_SHADER, fragment));
    attributes.forEach((name, i) => gl.bindAttribLocation(program, i, name));
    gl.linkProgram(program);
    return gl.getProgramParameter(program, gl.LINK_STATUS) ? program : null;
  };

  /**
   * A glass snow globe in `host` (an element with a size). `image` may be a URL, an <img> or a <canvas>.
   * Returns { destroy, shake(strength), set(options) } or null without WebGL2.
   */
  function SnowGlobe(host, options = {}) {
    const o = Object.assign(
      {
        image: null,
        size: 0.74,
        ior: 1.33,
        aberration: 0.25,
        glassThickness: 0.04,
        reflection: 1,
        snowCount: 12000,
        flakeSize: 1,
        fallSpeed: 1,
        swirl: 1,
        shadow: 0.6,
        intro: true,
        theme: 'dark',
        onShake: null,
        bleed: 0
      },
      options
    );
    const live = { current: o };
    const { image, snowCount, intro, swirl } = o;

    const reduce = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false;
    const canvas = document.createElement('canvas');
    canvas.className = 'snow-globe__canvas';
    host.classList.add('snow-globe');
    host.appendChild(canvas);
    // bleed > 0: the canvas reaches past the host on every side, so a dragged globe is never cut off.
    // It then ignores the pointer; the host (the globe's resting box) takes the events.
    const bleed = Math.max(0, o.bleed || 0);
    const target = bleed ? host : canvas;
    if (bleed) {
      canvas.style.inset = `${-bleed * 100}%`;
      canvas.style.width = canvas.style.height = `${(1 + 2 * bleed) * 100}%`;
      canvas.style.pointerEvents = 'none';
      host.style.touchAction = 'none';
    }
    const gl = canvas.getContext('webgl2', { alpha: true, premultipliedAlpha: true, antialias: false });
    if (!gl) {
      canvas.remove();
      return null;
    }
    const interiorProgram = glLink(gl, FULLSCREEN, INTERIOR);
    const compositeProgram = glLink(gl, FULLSCREEN, COMPOSITE);
    const flakeProgram = glLink(gl, FLAKE_VERT, FLAKE_FRAG, ['aLocal', 'aInfo']);
    if (!interiorProgram || !compositeProgram || !flakeProgram) {
      canvas.remove();
      return null;
    }
    const locs = new Map();
    const u = (program, name) => {
      const key = `${program === interiorProgram ? 'i' : program === compositeProgram ? 'c' : 'f'}:${name}`;
      if (!locs.has(key)) locs.set(key, gl.getUniformLocation(program, name));
      return locs.get(key);
    };

    const emptyVao = gl.createVertexArray();
    const flakeVao = gl.createVertexArray();
    const count = Math.max(0, Math.min(30000, Math.round(snowCount)));
    const flakeData = new Float32Array(Math.max(1, count) * 6);
    const flakeBuffer = gl.createBuffer();
    gl.bindVertexArray(flakeVao);
    gl.bindBuffer(gl.ARRAY_BUFFER, flakeBuffer);
    gl.bufferData(gl.ARRAY_BUFFER, flakeData.byteLength, gl.DYNAMIC_DRAW);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 24, 0);
    gl.enableVertexAttribArray(1);
    gl.vertexAttribPointer(1, 3, gl.FLOAT, false, 24, 12);
    gl.bindVertexArray(null);

    const imageTexture = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, imageTexture);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 1, 1, 0, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array([40, 44, 56, 255]));
    let imageOn = 0;
    const imageScale = [1, 1];

    const pileTexture = gl.createTexture();
    const pileHalf = new Uint16Array(PILE * PILE);
    const halfFloat = new Float32Array(1);
    const halfInt = new Uint32Array(halfFloat.buffer);
    const toHalf = v => {
      halfFloat[0] = v;
      const x = halfInt[0];
      const exp = ((x >> 23) & 0xff) - 112;
      if (exp <= 0) return 0;
      if (exp >= 31) return 0x7bff;
      return (exp << 10) | ((x >> 13) & 0x3ff);
    };
    gl.bindTexture(gl.TEXTURE_2D, pileTexture);
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.R16F, PILE, PILE, 0, gl.RED, gl.HALF_FLOAT, pileHalf);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);

    const interiorTexture = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, interiorTexture);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    const interiorFbo = gl.createFramebuffer();

    let disposed = false;
    const useImage = img => {
      if (disposed) return;
      gl.bindTexture(gl.TEXTURE_2D, imageTexture);
      gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, true);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, img);
      gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, false);
      gl.generateMipmap(gl.TEXTURE_2D);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.MIRRORED_REPEAT);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
      const w = img.naturalWidth || img.width;
      const h = img.naturalHeight || img.height;
      const aspect = w / h;
      imageScale[0] = aspect > 1 ? 1 / aspect : 1;
      imageScale[1] = aspect > 1 ? 1 : aspect;
      imageOn = 1;
      wake();
    };
    if (image instanceof HTMLCanvasElement) {
      // after the functions below exist
      queueMicrotask(() => useImage(image));
    } else if (image) {
      const img = image instanceof HTMLImageElement ? image : new Image();
      if (!(image instanceof HTMLImageElement)) {
        img.crossOrigin = 'anonymous';
        img.src = image;
      }
      if (img.complete && img.naturalWidth) queueMicrotask(() => useImage(img));
      else img.onload = () => useImage(img);
    }

    let width = 1;
    let height = 1;
    let ratio = 1;
    let raf = 0;
    let last = 0;
    let clock = 0;
    let visible = true;
    let fade = intro && !reduce ? 0 : 1;

    const pos = new Float32Array(count * 3);
    const vel = new Float32Array(count * 3);
    const radius = new Float32Array(count);
    const phase = new Float32Array(count);
    const response = new Float32Array(count);
    const settled = new Uint8Array(count);
    const pile = new Float32Array(PILE * PILE);
    const smoothA = new Float32Array(PILE * PILE);
    const smoothB = new Float32Array(PILE * PILE);
    const dropVolume = PILE_VOLUME / (Math.max(1, count) * 1.1 * (2 / PILE) * (2 / PILE));
    let swirlAmp = 0;
    const current = [0, 0, 0];

    const globe = { x: 0, y: 0, vx: 0, vy: 0, tx: 0, ty: 0, tiltX: 0, tiltZ: 0 };
    const drag = { active: false, moved: false, id: -1, sx: 0, sy: 0, ox: 0, oy: 0 };
    let lastPointer = null;

    const random = (() => {
      let s = 1234567;
      return () => {
        s = (s * 16807) % 2147483647;
        return s / 2147483647;
      };
    })();

    const floorY = (x, z) => -Math.sqrt(Math.max(0, 1 - x * x - z * z));
    const pileIndex = (x, z) => {
      const gx = Math.min(PILE - 1, Math.max(0, Math.floor((x * 0.5 + 0.5) * PILE)));
      const gz = Math.min(PILE - 1, Math.max(0, Math.floor((z * 0.5 + 0.5) * PILE)));
      return gz * PILE + gx;
    };
    const pileAt = (x, z) => {
      const fx = (x * 0.5 + 0.5) * PILE - 0.5;
      const fz = (z * 0.5 + 0.5) * PILE - 0.5;
      const x0 = Math.max(0, Math.min(PILE - 1, Math.floor(fx)));
      const z0 = Math.max(0, Math.min(PILE - 1, Math.floor(fz)));
      const x1 = Math.min(PILE - 1, x0 + 1);
      const z1 = Math.min(PILE - 1, z0 + 1);
      const tx = Math.max(0, Math.min(1, fx - x0));
      const tz = Math.max(0, Math.min(1, fz - z0));
      const a = pile[z0 * PILE + x0] + (pile[z0 * PILE + x1] - pile[z0 * PILE + x0]) * tx;
      const b = pile[z1 * PILE + x0] + (pile[z1 * PILE + x1] - pile[z1 * PILE + x0]) * tx;
      return a + (b - a) * tz;
    };
    const surfaceAt = (x, z, lim = 0.97) => -Math.sqrt(Math.max(0, lim * lim - x * x - z * z)) + pileAt(x, z);
    const deposit = (x, z, amount) => {
      const i = pileIndex(x, z);
      pile[i] = Math.max(0, Math.min(PILE_MAX, pile[i] + amount));
    };
    const cellSize = 2 / PILE;
    const insideFloor = new Uint8Array(PILE * PILE);
    for (let gz = 0; gz < PILE; gz++) {
      for (let gx = 0; gx < PILE; gx++) {
        const x = ((gx + 0.5) / PILE) * 2 - 1;
        const z = ((gz + 0.5) / PILE) * 2 - 1;
        insideFloor[gz * PILE + gx] = x * x + z * z < 0.86 ? 1 : 0;
      }
    }
    const relax = () => {
      const repose = cellSize * 0.42;
      for (let pass = 0; pass < 3; pass++) {
        for (let gz = 0; gz < PILE; gz++) {
          for (let gx = 0; gx < PILE; gx++) {
            const i = gz * PILE + gx;
            if (!insideFloor[i]) continue;
            const x = ((gx + 0.5) / PILE) * 2 - 1;
            const z = ((gz + 0.5) / PILE) * 2 - 1;
            const hi = floorY(x, z) + pile[i];
            const neighbours = [
              [gx + 1, gz],
              [gx, gz + 1]
            ];
            for (const [nx, nz] of neighbours) {
              if (nx >= PILE || nz >= PILE) continue;
              const j = nz * PILE + nx;
              if (!insideFloor[j]) continue;
              const xj = ((nx + 0.5) / PILE) * 2 - 1;
              const zj = ((nz + 0.5) / PILE) * 2 - 1;
              const hj = floorY(xj, zj) + pile[j];
              const diff = hi - hj;
              if (diff > repose && pile[i] > 0) {
                const move = Math.min(pile[i], (diff - repose) * 0.3);
                pile[i] -= move;
                pile[j] += move;
              } else if (-diff > repose && pile[j] > 0) {
                const move = Math.min(pile[j], (-diff - repose) * 0.3);
                pile[j] -= move;
                pile[i] += move;
              }
            }
          }
        }
      }
    };

    for (let i = 0; i < count; i++) {
      let x = 0;
      let y = 0;
      let z = 0;
      do {
        x = random() * 2 - 1;
        y = random() * 2 - 1;
        z = random() * 2 - 1;
      } while (x * x + y * y + z * z > 0.9);
      pos[i * 3] = x;
      pos[i * 3 + 1] = y;
      pos[i * 3 + 2] = z;
      const kind = random();
      radius[i] = kind < 0.68 ? 0.5 + random() * 0.5 : kind < 0.95 ? 1.0 + random() * 1.1 : 2.3 + random() * 2.4;
      phase[i] = random() * Math.PI * 2;
      response[i] = (1.6 + random() * 2.4) / (0.6 + radius[i] * 0.25);
    }

    const flow = (x, y, z, out) => {
      out[0] = current[0];
      out[1] = current[1];
      out[2] = current[2];
      if (swirlAmp < 0.002) return;
      const t = clock;
      const amp = swirlAmp * 0.5;
      const k1 = 2.4;
      const p1 = t * 0.7;
      const p2 = t * 0.9 + 1.1;
      const p3 = t * 0.6 + 2.3;
      out[0] += (Math.sin(k1 * z + p1) + 0.8 * Math.cos(k1 * y + p2)) * amp;
      out[1] += (0.65 * Math.sin(k1 * x + p3) + Math.cos(k1 * z + p1)) * amp;
      out[2] += (0.8 * Math.sin(k1 * y + p2) + 0.65 * Math.cos(k1 * x + p3)) * amp;
      const k2 = 5.6;
      const q1 = t * 1.3 + 4.0;
      const q2 = t * 1.1 + 0.4;
      const q3 = t * 1.5 + 5.2;
      const amp2 = amp * 0.5;
      out[0] += (Math.sin(k2 * y + q1) + 0.7 * Math.cos(k2 * z + q2)) * amp2;
      out[1] += (0.7 * Math.sin(k2 * z + q2) + Math.cos(k2 * x + q3)) * amp2;
      out[2] += (Math.sin(k2 * x + q3) + 0.7 * Math.cos(k2 * y + q1)) * amp2;
    };
    const shake = (strength, dx = random() - 0.5, dy = random() * 0.5) => {
      swirlAmp = Math.min(2.4, swirlAmp + strength * Math.max(0.2, live.current.swirl));
      current[0] += dx * strength * 0.8;
      current[1] += dy * strength * 0.8;
      current[2] += (random() - 0.5) * strength * 0.4;
    };

    const scratch = [0, 0, 0];
    let pileDirty = true;
    let freeCount = count;

    const simulate = dt => {
      const fall = 0.11 * Math.max(0.1, live.current.fallSpeed);
      swirlAmp *= Math.exp(-dt / 3.2);
      const decay = Math.exp(-dt * 0.9);
      current[0] *= decay;
      current[1] *= decay;
      current[2] *= decay;
      const agitation = swirlAmp + Math.hypot(current[0], current[1], current[2]) * 0.5;
      freeCount = 0;
      for (let i = 0; i < count; i++) {
        const k = i * 3;
        let x = pos[k];
        let y = pos[k + 1];
        let z = pos[k + 2];
        const r = radius[i] * 0.0035;
        if (settled[i]) {
          const depth = Math.max(0, surfaceAt(x, z) - y);
          const rate = Math.min(14, Math.max(0, agitation - 0.1) * 9) * Math.exp(-depth / 0.06);
          if (rate > 0 && random() < rate * dt) {
            settled[i] = 0;
            deposit(x, z, -dropVolume * radius[i]);
            pileDirty = true;
            flow(x, y, z, scratch);
            vel[k] = scratch[0] + (random() - 0.5) * 1.6 * agitation;
            vel[k + 1] = scratch[1] + 0.15 + (0.2 + random() * 0.9) * agitation;
            vel[k + 2] = scratch[2] + (random() - 0.5) * 1.6 * agitation;
          } else {
            continue;
          }
        }
        freeCount++;
        flow(x, y, z, scratch);
        const sink = fall * (0.32 + radius[i] * 0.22);
        const flutter = Math.sin(clock * 1.7 + phase[i]) * 0.018;
        const follow = Math.min(1, dt * response[i]);
        vel[k] += (scratch[0] + flutter - vel[k]) * follow;
        vel[k + 1] += (scratch[1] - sink - vel[k + 1]) * follow;
        vel[k + 2] += (scratch[2] + Math.cos(clock * 1.3 + phase[i]) * 0.014 - vel[k + 2]) * follow;
        if (agitation > 0.03) {
          const kick = agitation * 2.4 * Math.sqrt(dt);
          vel[k] += (random() - 0.5) * kick;
          vel[k + 1] += (random() - 0.5) * kick;
          vel[k + 2] += (random() - 0.5) * kick;
        }
        x += vel[k] * dt;
        y += vel[k + 1] * dt;
        z += vel[k + 2] * dt;
        const d = Math.hypot(x, y, z);
        const limit = 0.985 - r;
        if (d > limit) {
          const nx = x / d;
          const ny = y / d;
          const nz = z / d;
          x = nx * limit;
          y = ny * limit;
          z = nz * limit;
          const vn = vel[k] * nx + vel[k + 1] * ny + vel[k + 2] * nz;
          if (vn > 0) {
            vel[k] -= nx * vn * 1.4;
            vel[k + 1] -= ny * vn * 1.4;
            vel[k + 2] -= nz * vn * 1.4;
          }
        }
        const snowDepth = pileAt(x, z);
        const s = surfaceAt(x, z, limit);
        if (y < 0 && y < s + r * 0.5) {
          const flat = x * x + z * z < 0.42 || snowDepth > 0.03;
          if (flat && agitation < 0.5) {
            y = s + r * 0.4;
            settled[i] = 1;
            deposit(x, z, dropVolume * radius[i]);
            pileDirty = true;
          } else if (snowDepth > 0.01) {
            y = s;
            if (vel[k + 1] < 0) vel[k + 1] *= -0.3;
          }
        }
        pos[k] = x;
        pos[k + 1] = y;
        pos[k + 2] = z;
      }
      if (pileDirty) relax();
    };

    const uploadPile = () => {
      smoothA.set(pile);
      for (let pass = 0; pass < 2; pass++) {
        for (let gz = 0; gz < PILE; gz++) {
          for (let gx = 0; gx < PILE; gx++) {
            let sum = 0;
            let weight = 0;
            for (let oz = -1; oz <= 1; oz++) {
              for (let ox = -1; ox <= 1; ox++) {
                const nx = gx + ox;
                const nz = gz + oz;
                if (nx < 0 || nz < 0 || nx >= PILE || nz >= PILE) continue;
                const w = ox === 0 && oz === 0 ? 4 : ox === 0 || oz === 0 ? 2 : 1;
                sum += smoothA[nz * PILE + nx] * w;
                weight += w;
              }
            }
            smoothB[gz * PILE + gx] = sum / weight;
          }
        }
        smoothA.set(smoothB);
      }
      for (let i = 0; i < pile.length; i++) pileHalf[i] = toHalf(smoothA[i]);
      gl.bindTexture(gl.TEXTURE_2D, pileTexture);
      gl.pixelStorei(gl.UNPACK_ALIGNMENT, 2);
      gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, PILE, PILE, gl.RED, gl.HALF_FLOAT, pileHalf);
      gl.pixelStorei(gl.UNPACK_ALIGNMENT, 4);
      pileDirty = false;
    };

    const geometry = () => {
      const l = live.current;
      const R = ((Math.min(width, height) / (1 + 2 * bleed)) * Math.max(0.2, Math.min(0.95, l.size))) / 2;
      const focal = height / 2 / Math.tan((30 * Math.PI) / 360);
      const cam = [width / 2, height / 2, focal];
      const center = [width / 2 + globe.x, height / 2 + R * 0.09 + globe.y, 0];
      const Ri = R * (1 - Math.max(0.005, Math.min(0.2, l.glassThickness)));
      return { R, Ri, cam, center, focal };
    };

    const fillFlakes = g => {
      const l = live.current;
      const base = Math.max(0.2, l.flakeSize) * Math.max(0.8, g.R / 240);
      let drawn = 0;
      for (let i = 0; i < count; i++) {
        const k = i * 3;
        const x = pos[k];
        const y = pos[k + 1];
        const z = pos[k + 2];
        if (settled[i] && y < surfaceAt(x, z) - 0.006) continue;
        const big = radius[i] > 2.2;
        const near = Math.max(0, z);
        const twinkle = 0.85 + 0.15 * Math.sin(clock * 2.3 + phase[i] * 3.0);
        const off = drawn * 6;
        flakeData[off] = x;
        flakeData[off + 1] = y;
        flakeData[off + 2] = z;
        flakeData[off + 3] = base * radius[i] * (1 + near * 0.4);
        flakeData[off + 4] = (big ? 0.7 : settled[i] ? 0.8 : 0.95) * twinkle;
        flakeData[off + 5] = big ? 0.65 : 0.35;
        drawn++;
      }
      return drawn;
    };

    const render = () => {
      const l = live.current;
      const g = geometry();
      const day = l.theme === 'light' ? 1 : 0;
      const W = canvas.width;
      const H = canvas.height;
      if (pileDirty) uploadPile();

      gl.bindFramebuffer(gl.FRAMEBUFFER, interiorFbo);
      gl.viewport(0, 0, W, H);
      gl.clearColor(0, 0, 0, 0);
      gl.clear(gl.COLOR_BUFFER_BIT);
      gl.useProgram(interiorProgram);
      gl.bindVertexArray(emptyVao);
      gl.uniform1f(u(interiorProgram, 'uRatio'), ratio);
      gl.uniform3fv(u(interiorProgram, 'uCam'), g.cam);
      gl.uniform3fv(u(interiorProgram, 'uCenter'), g.center);
      gl.uniform1f(u(interiorProgram, 'uR'), g.R);
      gl.uniform1f(u(interiorProgram, 'uRi'), g.Ri);
      gl.uniform1f(u(interiorProgram, 'uIor'), Math.max(1.0, Math.min(2.2, l.ior)));
      gl.uniform1f(u(interiorProgram, 'uAber'), Math.max(0, l.aberration));
      const cx = Math.cos(globe.tiltX);
      const sx = Math.sin(globe.tiltX);
      const cz = Math.cos(globe.tiltZ);
      const sz = Math.sin(globe.tiltZ);
      gl.uniformMatrix3fv(u(interiorProgram, 'uTilt'), false, [cz, sz, 0, -sz * cx, cz * cx, sx, sz * sx, -cz * sx, cx]);
      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, imageTexture);
      gl.uniform1i(u(interiorProgram, 'uImage'), 0);
      gl.uniform2f(u(interiorProgram, 'uImageScale'), imageScale[0] * 0.92, imageScale[1] * 0.92);
      gl.uniform1f(u(interiorProgram, 'uImageOn'), imageOn);
      gl.activeTexture(gl.TEXTURE1);
      gl.bindTexture(gl.TEXTURE_2D, pileTexture);
      gl.uniform1i(u(interiorProgram, 'uPile'), 1);
      gl.uniform3f(u(interiorProgram, 'uLight'), -0.45, 0.8, 0.4);
      gl.uniform1f(u(interiorProgram, 'uDay'), day);
      gl.drawArrays(gl.TRIANGLES, 0, 3);

      const drawn = fillFlakes(g);
      if (drawn) {
        gl.useProgram(flakeProgram);
        gl.bindVertexArray(flakeVao);
        gl.bindBuffer(gl.ARRAY_BUFFER, flakeBuffer);
        gl.bufferSubData(gl.ARRAY_BUFFER, 0, flakeData, 0, drawn * 6);
        gl.uniform2f(u(flakeProgram, 'uView'), width, height);
        gl.uniform1f(u(flakeProgram, 'uRatio'), ratio);
        gl.uniform3fv(u(flakeProgram, 'uCam'), g.cam);
        gl.uniform3fv(u(flakeProgram, 'uCenter'), g.center);
        gl.uniform1f(u(flakeProgram, 'uR'), g.R);
        gl.uniform1f(u(flakeProgram, 'uScale'), g.Ri * 0.985);
        gl.uniform1f(u(flakeProgram, 'uIor'), Math.max(1.0, Math.min(2.2, l.ior)));
        gl.enable(gl.BLEND);
        gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
        gl.drawArrays(gl.POINTS, 0, drawn);
        gl.disable(gl.BLEND);
      }

      gl.bindFramebuffer(gl.FRAMEBUFFER, null);
      gl.viewport(0, 0, W, H);
      gl.clearColor(0, 0, 0, 0);
      gl.clear(gl.COLOR_BUFFER_BIT);
      gl.useProgram(compositeProgram);
      gl.bindVertexArray(emptyVao);
      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, interiorTexture);
      gl.uniform1i(u(compositeProgram, 'uInterior'), 0);
      gl.uniform2f(u(compositeProgram, 'uView'), width, height);
      gl.uniform1f(u(compositeProgram, 'uRatio'), ratio);
      gl.uniform3fv(u(compositeProgram, 'uCam'), g.cam);
      gl.uniform3fv(u(compositeProgram, 'uCenter'), g.center);
      gl.uniform1f(u(compositeProgram, 'uR'), g.R);
      gl.uniform1f(u(compositeProgram, 'uReflection'), Math.max(0, l.reflection));
      gl.uniform1f(u(compositeProgram, 'uShadow'), Math.max(0, l.shadow));
      gl.uniform1f(u(compositeProgram, 'uDay'), day);
      gl.uniform1f(u(compositeProgram, 'uFade'), fade);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
    };

    const resize = () => {
      const rect = canvas.getBoundingClientRect();
      width = Math.max(1, rect.width);
      height = Math.max(1, rect.height);
      ratio = Math.min(2, window.devicePixelRatio || 1);
      canvas.width = Math.round(width * ratio);
      canvas.height = Math.round(height * ratio);
      gl.bindTexture(gl.TEXTURE_2D, interiorTexture);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, canvas.width, canvas.height, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
      gl.bindFramebuffer(gl.FRAMEBUFFER, interiorFbo);
      gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, interiorTexture, 0);
      gl.bindFramebuffer(gl.FRAMEBUFFER, null);
      wake();
    };

    let idleFrames = 0;
    const loop = now => {
      raf = 0;
      if (!visible) return;
      const frame = last ? Math.min(1 / 30, (now - last) / 1000) : 1 / 60;
      last = now;
      clock += frame;
      fade = Math.min(1, fade + frame / 0.7);

      const prevVx = globe.vx;
      const prevVy = globe.vy;
      const k = drag.active ? 260 : 110;
      const c = drag.active ? 26 : 9;
      globe.vx += ((globe.tx - globe.x) * k - globe.vx * c) * frame;
      globe.vy += ((globe.ty - globe.y) * k - globe.vy * c) * frame;
      globe.x += globe.vx * frame;
      globe.y += globe.vy * frame;
      const g = geometry();
      const ax = (globe.vx - prevVx) / frame / g.R;
      const ay = (globe.vy - prevVy) / frame / g.R;
      const jolt = Math.hypot(ax, ay);
      if (jolt > 0.2) {
        const s = Math.max(0.2, live.current.swirl);
        current[0] -= ax * frame * 0.12 * s;
        current[1] -= ay * frame * 0.12 * s;
        swirlAmp = Math.min(2.8, swirlAmp + jolt * frame * 0.07 * s);
      }
      globe.tiltZ += (Math.max(-0.35, Math.min(0.35, (-globe.vx / g.R) * 0.12)) - globe.tiltZ) * Math.min(1, frame * 10);
      globe.tiltX += (Math.max(-0.35, Math.min(0.35, (globe.vy / g.R) * 0.12)) - globe.tiltX) * Math.min(1, frame * 10);

      if (!reduce) {
        simulate(frame / 2);
        simulate(frame / 2);
      }
      render();
      const moving =
        Math.abs(globe.vx) + Math.abs(globe.vy) > 0.5 ||
        Math.abs(globe.tx - globe.x) + Math.abs(globe.ty - globe.y) > 0.5;
      const active = moving || drag.active || freeCount > 0 || swirlAmp > 0.01 || fade < 1;
      idleFrames = active ? 0 : idleFrames + 1;
      if (idleFrames < 20) raf = requestAnimationFrame(loop);
    };

    function wake() {
      idleFrames = 0;
      if (!raf && visible && !disposed) {
        last = 0;
        raf = requestAnimationFrame(loop);
      }
    }

    if (intro && !reduce) {
      swirlAmp = 1.4 * Math.max(0.2, swirl);
      current[1] = 0.5;
    } else {
      for (let s = 0; s < 1400; s++) {
        clock += 1 / 30;
        simulate(1 / 30);
        if (freeCount === 0) break;
      }
    }

    const local = event => {
      const rect = canvas.getBoundingClientRect();
      return { x: event.clientX - rect.left, y: rect.height - (event.clientY - rect.top) };
    };
    const insideGlobe = p => {
      const g = geometry();
      return Math.hypot(p.x - g.center[0], p.y - g.center[1]) < g.R * 1.02;
    };
    const onDown = event => {
      const p = local(event);
      if (!insideGlobe(p)) return;
      drag.active = true;
      drag.moved = false;
      drag.id = event.pointerId;
      drag.sx = p.x;
      drag.sy = p.y;
      drag.ox = globe.x;
      drag.oy = globe.y;
      target.setPointerCapture(event.pointerId);
      host.classList.add('is-dragging');
      wake();
    };
    const onMove = event => {
      const p = local(event);
      if (drag.active && drag.id === event.pointerId) {
        const dx = p.x - drag.sx;
        const dy = p.y - drag.sy;
        if (Math.hypot(dx, dy) > 4) drag.moved = true;
        const g = geometry();
        const limit = g.R * 0.9;
        const len = Math.hypot(dx, dy);
        const k = len > limit ? limit / len + (1 - limit / len) * 0.25 : 1;
        // Keep the whole sphere (plus room for the spring's overshoot) inside the canvas.
        const roomX = Math.max(0, width / 2 - g.R * 1.2);
        const roomY = Math.max(0, height / 2 - g.R * 1.3);
        globe.tx = Math.max(-roomX, Math.min(roomX, drag.ox + dx * k));
        globe.ty = Math.max(-roomY, Math.min(roomY, drag.oy + dy * k));
        wake();
        return;
      }
      const inside = insideGlobe(p);
      target.style.cursor = inside ? 'grab' : '';
      if (inside && lastPointer && event.pointerType === 'mouse') {
        const dt = Math.max(0.008, (event.timeStamp - lastPointer.t) / 1000);
        const speed = Math.hypot(p.x - lastPointer.x, p.y - lastPointer.y) / dt / geometry().R;
        if (speed > 0.5 && swirlAmp < 0.35) {
          swirlAmp = Math.min(0.35, swirlAmp + speed * 0.004 * Math.max(0.2, live.current.swirl));
          current[0] += ((p.x - lastPointer.x) / geometry().R) * 0.04;
          current[1] += ((p.y - lastPointer.y) / geometry().R) * 0.04;
          wake();
        }
      }
      lastPointer = { x: p.x, y: p.y, t: event.timeStamp };
    };
    const onUp = event => {
      if (!drag.active || drag.id !== event.pointerId) return;
      drag.active = false;
      host.classList.remove('is-dragging');
      globe.tx = 0;
      globe.ty = 0;
      if (!drag.moved) {
        shake(1.1);
        globe.vy += geometry().R * 2.2;
        if (typeof o.onShake === 'function') o.onShake();
      }
      wake();
    };
    const onLeave = () => {
      lastPointer = null;
    };

    const observer = new ResizeObserver(resize);
    observer.observe(host);
    const io = new IntersectionObserver(entries => {
      visible = entries.some(entry => entry.isIntersecting);
      if (visible) wake();
    });
    io.observe(host);
    target.addEventListener('pointerdown', onDown);
    target.addEventListener('pointermove', onMove);
    target.addEventListener('pointerup', onUp);
    target.addEventListener('pointercancel', onUp);
    target.addEventListener('pointerleave', onLeave);
    resize();

    return {
      shake(strength = 1.1) {
        shake(strength);
        globe.vy += geometry().R * 2;
        wake();
      },
      set(next) {
        Object.assign(o, next);
        wake();
      },
      destroy() {
        disposed = true;
        cancelAnimationFrame(raf);
        observer.disconnect();
        io.disconnect();
        target.removeEventListener('pointerdown', onDown);
        target.removeEventListener('pointermove', onMove);
        target.removeEventListener('pointerup', onUp);
        target.removeEventListener('pointercancel', onUp);
        target.removeEventListener('pointerleave', onLeave);
        gl.deleteTexture(imageTexture);
        gl.deleteTexture(pileTexture);
        gl.deleteTexture(interiorTexture);
        gl.deleteFramebuffer(interiorFbo);
        gl.deleteBuffer(flakeBuffer);
        gl.deleteVertexArray(flakeVao);
        gl.deleteVertexArray(emptyVao);
        gl.deleteProgram(interiorProgram);
        gl.deleteProgram(compositeProgram);
        gl.deleteProgram(flakeProgram);
        canvas.remove();
      }
    };
  }

  window.StowawayFX = { SplashCursor, SnowGlobe };
})();
