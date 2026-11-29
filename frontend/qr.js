'use strict';

// Pure-JS ISO-18004 QR Code encoder (Byte mode, ECC Level L, Versions 1..22)
// Zero external dependencies; renders high-contrast SVG & PNG for offline camera scanning.
(function (root) {
  const GF_EXP = new Uint8Array(512);
  const GF_LOG = new Uint8Array(256);
  (() => {
    let x = 1;
    for (let i = 0; i < 255; i++) {
      GF_EXP[i] = x;
      GF_LOG[x] = i;
      x <<= 1;
      if (x & 0x100) x ^= 0x11d;
    }
    for (let i = 255; i < 512; i++) GF_EXP[i] = GF_EXP[i - 255];
  })();

  function gfMul(a, b) {
    if (a === 0 || b === 0) return 0;
    return GF_EXP[GF_LOG[a] + GF_LOG[b]];
  }

  function rsGeneratorPoly(ecCount) {
    let poly = [1];
    for (let i = 0; i < ecCount; i++) {
      const next = new Array(poly.length + 1).fill(0);
      const factor = GF_EXP[i];
      for (let j = 0; j < poly.length; j++) {
        next[j] ^= poly[j];
        next[j + 1] ^= gfMul(poly[j], factor);
      }
      poly = next;
    }
    return poly;
  }

  function rsComputeRemainder(data, ecCount) {
    const gen = rsGeneratorPoly(ecCount);
    const res = new Uint8Array(data.length + ecCount);
    res.set(data, 0);
    for (let i = 0; i < data.length; i++) {
      const coef = res[i];
      if (coef !== 0) {
        for (let j = 1; j < gen.length; j++) {
          res[i + j] ^= gfMul(gen[j], coef);
        }
      }
    }
    return res.slice(data.length);
  }

  // Versions 1..22 at ECC Level L: [totalDataCodewords, ecPerBlock, g1Blocks, g1Data, g2Blocks, g2Data]
  const VER_L = [
    null,
    [19, 7, 1, 19, 0, 0],
    [34, 10, 1, 34, 0, 0],
    [55, 15, 1, 55, 0, 0],
    [80, 20, 1, 80, 0, 0],
    [108, 26, 1, 108, 0, 0],
    [136, 18, 2, 68, 0, 0],
    [156, 20, 2, 78, 0, 0],
    [194, 24, 2, 97, 0, 0],
    [232, 30, 2, 116, 0, 0],
    [274, 18, 2, 68, 2, 69],
    [324, 20, 4, 81, 0, 0],
    [370, 24, 2, 92, 2, 93],
    [428, 26, 4, 107, 0, 0],
    [461, 30, 3, 115, 1, 116],
    [523, 22, 5, 87, 1, 88],
    [589, 24, 5, 98, 1, 99],
    [647, 28, 1, 107, 5, 108],
    [721, 30, 5, 120, 1, 121],
    [795, 28, 3, 113, 4, 114],
    [861, 28, 3, 107, 5, 108],
    [932, 28, 4, 116, 4, 117],
    [1006, 28, 2, 111, 7, 112],
  ];

  const ALIGN_POS = [
    [], [], [6, 18], [6, 22], [6, 26], [6, 30], [6, 34],
    [6, 22, 38], [6, 24, 42], [6, 26, 46], [6, 28, 50], [6, 30, 54],
    [6, 32, 58], [6, 34, 62], [6, 26, 46, 66], [6, 26, 48, 70],
    [6, 26, 50, 74], [6, 30, 54, 78], [6, 30, 56, 82], [6, 30, 58, 86],
    [6, 34, 62, 90], [6, 28, 50, 72, 94], [6, 26, 50, 74, 98],
  ];

  function encodeUtf8Bytes(str) {
    if (typeof TextEncoder !== 'undefined') return Array.from(new TextEncoder().encode(str));
    const utf8 = unescape(encodeURIComponent(str));
    const arr = [];
    for (let i = 0; i < utf8.length; i++) arr.push(utf8.charCodeAt(i));
    return arr;
  }

  function pickVersion(byteLen) {
    for (let v = 1; v < VER_L.length; v++) {
      const cap = VER_L[v][0];
      const hdrBits = 4 + (v < 10 ? 8 : 16);
      const totalBits = hdrBits + byteLen * 8;
      if (totalBits <= cap * 8) return v;
    }
    return -1;
  }

  function makeDataCodewords(bytes, version) {
    const [cap, ecPerBlock, g1B, g1D, g2B, g2D] = VER_L[version];
    const bits = [];
    const pushBits = (val, len) => {
      for (let i = len - 1; i >= 0; i--) bits.push((val >> i) & 1);
    };
    pushBits(0b0100, 4); // Byte mode
    pushBits(bytes.length, version < 10 ? 8 : 16);
    for (const b of bytes) pushBits(b, 8);
    const maxBits = cap * 8;
    const term = Math.min(4, maxBits - bits.length);
    for (let i = 0; i < term; i++) bits.push(0);
    while (bits.length % 8 !== 0) bits.push(0);
    const data = [];
    for (let i = 0; i < bits.length; i += 8) {
      let byte = 0;
      for (let b = 0; b < 8; b++) byte = (byte << 1) | bits[i + b];
      data.push(byte);
    }
    let padToggle = 0;
    while (data.length < cap) {
      data.push(padToggle % 2 === 0 ? 0xec : 0x11);
      padToggle++;
    }

    const dataBlocks = [];
    const ecBlocks = [];
    let offset = 0;
    for (let i = 0; i < g1B; i++) {
      const blk = Uint8Array.from(data.slice(offset, offset + g1D));
      offset += g1D;
      dataBlocks.push(blk);
      ecBlocks.push(rsComputeRemainder(blk, ecPerBlock));
    }
    for (let i = 0; i < g2B; i++) {
      const blk = Uint8Array.from(data.slice(offset, offset + g2D));
      offset += g2D;
      dataBlocks.push(blk);
      ecBlocks.push(rsComputeRemainder(blk, ecPerBlock));
    }

    const interleaved = [];
    const maxD = Math.max(g1D, g2D);
    for (let c = 0; c < maxD; c++) {
      for (const blk of dataBlocks) if (c < blk.length) interleaved.push(blk[c]);
    }
    for (let c = 0; c < ecPerBlock; c++) {
      for (const ec of ecBlocks) interleaved.push(ec[c]);
    }
    return interleaved;
  }

  function bchFormatInfo(maskId) {
    // ECC L = 01
    const data = (0b01 << 3) | (maskId & 7);
    let rem = data << 10;
    for (let i = 4; i >= 0; i--) {
      if ((rem >> (i + 10)) & 1) rem ^= 0b10100110111 << i;
    }
    return ((data << 10) | rem) ^ 0b101010000010010;
  }

  function bchVersionInfo(ver) {
    let rem = ver << 12;
    for (let i = 5; i >= 0; i--) {
      if ((rem >> (i + 12)) & 1) rem ^= 0b1111100100101 << i;
    }
    return (ver << 12) | rem;
  }

  function buildMatrix(text) {
    const bytes = encodeUtf8Bytes(text);
    const version = pickVersion(bytes.length);
    if (version < 1) return null;
    const codewords = makeDataCodewords(bytes, version);
    const size = version * 4 + 17;

    const createGrid = () => Array.from({ length: size }, () => new Int8Array(size).fill(-1));
    const fixed = Array.from({ length: size }, () => new Uint8Array(size));
    const base = createGrid();

    const setMod = (r, c, v, isFunc) => {
      if (r < 0 || c < 0 || r >= size || c >= size) return;
      base[r][c] = v ? 1 : 0;
      if (isFunc) fixed[r][c] = 1;
    };

    const drawFinder = (top, left) => {
      for (let dr = -1; dr <= 7; dr++) {
        for (let dc = -1; dc <= 7; dc++) {
          const r = top + dr;
          const c = left + dc;
          if (r < 0 || c < 0 || r >= size || c >= size) continue;
          const on =
            dr >= 0 && dr <= 6 && dc >= 0 && dc <= 6 &&
            (dr === 0 || dr === 6 || dc === 0 || dc === 6 || (dr >= 2 && dr <= 4 && dc >= 2 && dc <= 4));
          setMod(r, c, on ? 1 : 0, true);
        }
      }
    };

    drawFinder(0, 0);
    drawFinder(0, size - 7);
    drawFinder(size - 7, 0);

    // Timing patterns
    for (let i = 8; i < size - 8; i++) {
      const bit = (i % 2 === 0) ? 1 : 0;
      setMod(6, i, bit, true);
      setMod(i, 6, bit, true);
    }

    // Alignment patterns
    const centers = ALIGN_POS[version];
    for (const r0 of centers) {
      for (const c0 of centers) {
        if (fixed[r0][c0]) continue;
        for (let dr = -2; dr <= 2; dr++) {
          for (let dc = -2; dc <= 2; dc++) {
            const on = Math.abs(dr) === 2 || Math.abs(dc) === 2 || (dr === 0 && dc === 0);
            setMod(r0 + dr, c0 + dc, on ? 1 : 0, true);
          }
        }
      }
    }

    // Reserve format areas + dark module
    for (let i = 0; i < 9; i++) {
      if (i !== 6) {
        setMod(8, i, 0, true);
        setMod(i, 8, 0, true);
      }
      if (i < 8) {
        setMod(8, size - 1 - i, 0, true);
        if (i < 7) setMod(size - 1 - i, 8, 0, true);
      }
    }
    setMod(size - 8, 8, 1, true);

    if (version >= 7) {
      const vBits = bchVersionInfo(version);
      for (let i = 0; i < 18; i++) {
        const bit = (vBits >> i) & 1;
        const a = Math.floor(i / 3);
        const b = (size - 11) + (i % 3);
        setMod(a, b, bit, true);
        setMod(b, a, bit, true);
      }
    }

    // Place data bits in zig-zag
    let cwIdx = 0;
    let bitIdx = 7;
    const nextBit = () => {
      if (cwIdx >= codewords.length) return 0;
      const b = (codewords[cwIdx] >> bitIdx) & 1;
      bitIdx--;
      if (bitIdx < 0) {
        bitIdx = 7;
        cwIdx++;
      }
      return b;
    };

    let up = true;
    for (let col = size - 1; col >= 1; col -= 2) {
      if (col === 6) col--;
      for (let step = 0; step < size; step++) {
        const r = up ? (size - 1 - step) : step;
        for (let dx = 0; dx < 2; dx++) {
          const c = col - dx;
          if (!fixed[r][c]) base[r][c] = nextBit();
        }
      }
      up = !up;
    }

    const maskPred = (id, r, c) => {
      switch (id) {
        case 0: return (r + c) % 2 === 0;
        case 1: return r % 2 === 0;
        case 2: return c % 3 === 0;
        case 3: return (r + c) % 3 === 0;
        case 4: return (Math.floor(r / 2) + Math.floor(c / 3)) % 2 === 0;
        case 5: return ((r * c) % 2) + ((r * c) % 3) === 0;
        case 6: return (((r * c) % 2) + ((r * c) % 3)) % 2 === 0;
        default: return (((r + c) % 2) + ((r * c) % 3)) % 2 === 0;
      }
    };

    const scoreMatrix = (m) => {
      let pen = 0;
      for (let r = 0; r < size; r++) {
        let run = 1;
        let last = m[r][0];
        for (let c = 1; c < size; c++) {
          if (m[r][c] === last) run++;
          else {
            if (run >= 5) pen += 3 + (run - 5);
            last = m[r][c];
            run = 1;
          }
        }
        if (run >= 5) pen += 3 + (run - 5);
      }
      for (let c = 0; c < size; c++) {
        let run = 1;
        let last = m[0][c];
        for (let r = 1; r < size; r++) {
          if (m[r][c] === last) run++;
          else {
            if (run >= 5) pen += 3 + (run - 5);
            last = m[r][c];
            run = 1;
          }
        }
        if (run >= 5) pen += 3 + (run - 5);
      }
      for (let r = 0; r < size - 1; r++) {
        for (let c = 0; c < size - 1; c++) {
          const v = m[r][c];
          if (v === m[r][c + 1] && v === m[r + 1][c] && v === m[r + 1][c + 1]) pen += 3;
        }
      }
      return pen;
    };

    let bestMask = 0;
    let bestScore = Infinity;
    let bestMat = null;

    for (let mask = 0; mask < 8; mask++) {
      const m = base.map((row) => Int8Array.from(row));
      for (let r = 0; r < size; r++) {
        for (let c = 0; c < size; c++) {
          if (!fixed[r][c] && maskPred(mask, r, c)) m[r][c] ^= 1;
        }
      }
      const fBits = bchFormatInfo(mask);
      for (let i = 0; i < 15; i++) {
        const bit = (fBits >> i) & 1;
        if (i < 6) m[8][i] = bit;
        else if (i === 6) m[8][7] = bit;
        else if (i === 7) m[8][8] = bit;
        else if (i === 8) m[7][8] = bit;
        else m[14 - i][8] = bit;

        if (i < 7) m[size - 1 - i][8] = bit;
        else m[8][size - 15 + i] = bit;
      }
      const sc = scoreMatrix(m);
      if (sc < bestScore) {
        bestScore = sc;
        bestMask = mask;
        bestMat = m;
      }
    }
    void bestMask;
    return bestMat;
  }

  function toSvg(text, sizePx = 240) {
    const m = buildMatrix(text);
    if (!m) return '';
    const n = m.length;
    const quiet = 3;
    const total = n + quiet * 2;
    let paths = '';
    for (let r = 0; r < n; r++) {
      let c = 0;
      while (c < n) {
        if (m[r][c]) {
          const start = c;
          while (c < n && m[r][c]) c++;
          paths += `M${start + quiet},${r + quiet}h${c - start}v1h-${c - start}z`;
        } else {
          c++;
        }
      }
    }
    return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${total} ${total}" width="${sizePx}" height="${sizePx}" shape-rendering="crispEdges"><rect width="${total}" height="${total}" rx="2" fill="#ffffff"/><path d="${paths}" fill="#0a0f18"/></svg>`;
  }

  function toPngDataUrl(text, sizePx = 560) {
    const m = buildMatrix(text);
    if (!m) return null;
    const n = m.length;
    const quiet = 4;
    const total = n + quiet * 2;
    const scale = Math.max(4, Math.floor(sizePx / total));
    const dim = total * scale;
    const canvas = document.createElement('canvas');
    canvas.width = dim;
    canvas.height = dim;
    const ctx = canvas.getContext('2d');
    ctx.fillStyle = '#ffffff';
    ctx.fillRect(0, 0, dim, dim);
    ctx.fillStyle = '#0a0f18';
    for (let r = 0; r < n; r++) {
      for (let c = 0; c < n; c++) {
        if (m[r][c]) ctx.fillRect((c + quiet) * scale, (r + quiet) * scale, scale, scale);
      }
    }
    return canvas.toDataURL('image/png');
  }

  function encodeBase64Url(str) {
    const bytes = encodeUtf8Bytes(str);
    let bin = '';
    for (let i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i]);
    return btoa(bin).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
  }

  function decodeBase64Url(b64) {
    const pad = b64.replace(/-/g, '+').replace(/_/g, '/');
    const padded = pad + '='.repeat((4 - (pad.length % 4)) % 4);
    const bin = atob(padded);
    const bytes = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
    if (typeof TextDecoder !== 'undefined') return new TextDecoder().decode(bytes);
    let s = '';
    for (let i = 0; i < bytes.length; i++) s += `%${bytes[i].toString(16).padStart(2, '0')}`;
    return decodeURIComponent(s);
  }

  root.AmorikQR = {
    toSvg,
    toPngDataUrl,
    encodeBase64Url,
    decodeBase64Url,
    canEncode(text) {
      return pickVersion(encodeUtf8Bytes(text).length) > 0;
    },
  };
})(window);
