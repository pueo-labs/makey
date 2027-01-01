(() => {
  const data = JSON.parse(document.getElementById('model').textContent);
  const canvas = document.getElementById('view'), slider = document.getElementById('open');
  const gl = canvas.getContext('webgl', {antialias: true});
  if (!gl) { canvas.hidden = true; slider.parentElement.hidden = true; document.getElementById('still').hidden = false; return; }
  const shader = (type, src) => { const s = gl.createShader(type); gl.shaderSource(s, src); gl.compileShader(s); return s; };
  const prog = gl.createProgram();
  gl.attachShader(prog, shader(gl.VERTEX_SHADER, `attribute vec3 p,n;uniform mat3 r;uniform vec3 c,s;uniform float dz;varying vec3 v;
    void main(){vec3 q=r*(p+vec3(0,0,dz)-c);v=r*n;gl_Position=vec4(q*s,1);}`));
  gl.attachShader(prog, shader(gl.FRAGMENT_SHADER, `precision mediump float;varying vec3 v;uniform vec3 col;
    void main(){vec3 n=normalize(v);float l=.42+.6*abs(dot(n,normalize(vec3(-.35,.6,.72))));gl_FragColor=vec4(col*l,1);}`));
  gl.linkProgram(prog); gl.useProgram(prog); gl.enable(gl.DEPTH_TEST);
  const at = k => gl.getAttribLocation(prog, k), un = k => gl.getUniformLocation(prog, k);
  const parts = data.parts.map(m => {
    const raw = Uint8Array.from(atob(m.data), c => c.charCodeAt(0));
    const q = new Int16Array(raw.buffer), out = new Float32Array(q.length * 2);
    for (let i = 0; i < q.length; i += 9) {
      const t = Array.from(q.subarray(i, i + 9), v => v / 50);
      const a = [t[3]-t[0], t[4]-t[1], t[5]-t[2]], b = [t[6]-t[0], t[7]-t[1], t[8]-t[2]];
      const n = [a[1]*b[2]-a[2]*b[1], a[2]*b[0]-a[0]*b[2], a[0]*b[1]-a[1]*b[0]];
      for (let k = 0; k < 3; k++) out.set([t[k*3], t[k*3+1], t[k*3+2], ...n], i * 2 + k * 6);
    }
    const buf = gl.createBuffer(); gl.bindBuffer(gl.ARRAY_BUFFER, buf); gl.bufferData(gl.ARRAY_BUFFER, out, gl.STATIC_DRAW);
    return {...m, buf, count: out.length / 6};
  });
  let yaw = -0.6, pitch = 0.95, zoom = 1;
  const draw = () => {
    const d = devicePixelRatio || 1, w = canvas.clientWidth * d, h = canvas.clientHeight * d;
    if (canvas.width !== w || canvas.height !== h) { canvas.width = w; canvas.height = h; }
    gl.viewport(0, 0, w, h); gl.clearColor(0, 0, 0, 0); gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    const [cy, sy, cp, sp] = [Math.cos(yaw), Math.sin(yaw), Math.cos(pitch), Math.sin(pitch)];
    // Column-major: turn about z, then tip the top away from the viewer.
    gl.uniformMatrix3fv(un('r'), false, [cy, sy*cp, -sy*sp, -sy, cy*cp, -cy*sp, 0, sp, cp]);
    const open = slider.value / 100, lift = data.lift * open;
    gl.uniform3fv(un('c'), [data.size[0]/2, data.size[1]/2, (data.size[2] + lift) / 2]);
    const s = zoom * 1.7 / Math.hypot(data.size[0], data.size[1], data.size[2] + lift), k = Math.min(w, h);
    gl.uniform3fv(un('s'), [s * k / w, s * k / h, -s * 0.5]);
    for (const p of parts) {
      gl.uniform1f(un('dz'), lift * p.lift); gl.uniform3fv(un('col'), p.color);
      gl.bindBuffer(gl.ARRAY_BUFFER, p.buf);
      for (const [name, off] of [['p', 0], ['n', 12]]) { gl.enableVertexAttribArray(at(name)); gl.vertexAttribPointer(at(name), 3, gl.FLOAT, false, 24, off); }
      gl.drawArrays(gl.TRIANGLES, 0, p.count);
    }
  };
  canvas.onpointerdown = e => canvas.setPointerCapture(e.pointerId);
  canvas.onpointermove = e => { if (e.buttons) { yaw += e.movementX * 0.01; pitch = Math.max(0, Math.min(3.1, pitch + e.movementY * 0.01)); draw(); } };
  canvas.onwheel = e => { e.preventDefault(); zoom = Math.max(0.4, Math.min(6, zoom * Math.exp(-e.deltaY * 0.001))); draw(); };
  slider.oninput = draw; addEventListener('resize', draw); draw();
})();
