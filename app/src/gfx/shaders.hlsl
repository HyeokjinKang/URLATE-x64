// Every shape is one quad whose pixels are covered by a distance function.

cbuffer Frame : register(b0) {
  float2 viewport;
  float2 unused;
};

Texture2D image : register(t0);
Texture2D glyphs : register(t1);
Texture2D ramps : register(t2);
SamplerState smooth : register(s0);

struct Instance {
  float4 basis : BASIS;     // a, b, c, d of the transform
  float4 origin : ORIGIN;   // e, f of the transform, alpha, radius of the mask
  float4 bounds : BOUNDS;   // quad in local units
  float4 p0 : SHAPEA;
  float4 p1 : SHAPEB;
  float4 axis : AXIS;       // gradient geometry
  float4 color0 : COLORA;
  float4 color1 : COLORB;
  uint4 mode : MODE;        // shape, paint, ramp row, additive
  float4 mask : MASK;       // corners of what is kept, in px before the tilt
  float4 tilt : TILT;       // center, turn around the x axis and around the y axis
};

struct Pixel {
  float4 position : SV_Position;
  float2 at : TEXCOORD0;
  nointerpolation float4 origin : ORIGIN;
  nointerpolation float4 bounds : BOUNDS;
  nointerpolation float4 p0 : SHAPEA;
  nointerpolation float4 p1 : SHAPEB;
  nointerpolation float4 axis : AXIS;
  nointerpolation float4 color0 : COLORA;
  nointerpolation float4 color1 : COLORB;
  nointerpolation uint4 mode : MODE;
  nointerpolation float4 contrast : CONTRAST;
  nointerpolation float4 mask : MASK;
  nointerpolation float radius : RADIUS;
  float2 flat : TEXCOORD1;  // place before the tilt
};

static const float PI = 3.14159265;
// Distance of the viewer, in heights of the screen
static const float PERSPECTIVE = 1.2;
static const float2 TIP = float2(0.80901699, -0.58778525);

/* ---- Text contrast ------------------------------------------------------- */

float3 toLinear(float3 c) {
  return c <= 0.04045 ? c / 12.92 : pow((c + 0.055) / 1.055, 2.4);
}

float fromLinear(float c) {
  return c <= 0.0031308 ? c * 12.92 : 1.055 * pow(c, 1 / 2.4) - 0.055;
}

// Brightness of the text in the eight steps of Chrome, its opposite, and both in linear light
float4 textContrast(float3 ink) {
  float light = fromLinear(dot(toLinear(saturate(ink)), float3(0.2126, 0.7152, 0.0722)));
  uint level = (uint)round(light * 255) >> 5;
  float source = ((level << 5) | (level << 2) | (level >> 1)) / 255.0;
  return float4(source, 1 - source, toLinear(float3(source, 1 - source, 0)).xy);
}

// Correction of letter coverage that Chrome makes for the brightness
float textCoverage(float raw, float4 contrast) {
  float a = raw + (1 - raw) * contrast.w * raw;
  return saturate((fromLinear(lerp(contrast.w, contrast.z, a)) - contrast.y) / (contrast.x - contrast.y));
}

Pixel vs(uint vertex : SV_VertexID, Instance i) {
  float2 corner = float2(vertex & 1, vertex >> 1);
  float2 at = lerp(i.bounds.xy, i.bounds.zw, corner);
  float2 screen = at.x * i.basis.xy + at.y * i.basis.zw + i.origin.xy;
  float2 s = sin(i.tilt.zw);
  float2 c = cos(i.tilt.zw);
  float2 away = screen - i.tilt.xy;
  float2 turned = float2(away.x * c.y, away.y * c.x + away.x * s.y * s.x);
  float depth = 1 - (away.y * s.x - away.x * s.y * c.x) / (PERSPECTIVE * viewport.y);
  float2 place = turned + i.tilt.xy * depth;
  Pixel o;
  o.position = float4(place / viewport * float2(2, -2) + float2(-1, 1) * depth, 0, depth);
  o.at = at;
  o.origin = float4(i.origin.xyz, sqrt(abs(i.basis.x * i.basis.w - i.basis.y * i.basis.z)));
  o.mask = i.mask;
  o.radius = i.origin.w;
  o.flat = screen;
  o.bounds = i.bounds;
  o.p0 = i.p0;
  o.p1 = i.p1;
  o.axis = i.axis;
  o.color0 = i.color0;
  o.color1 = i.color1;
  o.mode = i.mode;
  o.contrast = i.mode.x == 6 ? textContrast(i.mode.y == 0 ? i.color0.rgb : 0.5) : 0;
  return o;
}

/* ---- Distances ---------------------------------------------------------- */

float boxDistance(float2 p, float2 halfSize, float radius) {
  float2 q = abs(p) - halfSize + radius;
  return min(max(q.x, q.y), 0) + length(max(q, 0)) - radius;
}

float segmentDistance(float2 p, float2 a, float2 b) {
  float2 pa = p - a;
  float2 ba = b - a;
  return length(pa - ba * saturate(dot(pa, ba) / max(dot(ba, ba), 1e-9)));
}

float buttDistance(float2 p, float2 a, float2 b, float halfWidth) {
  float2 ba = b - a;
  float size = max(length(ba), 1e-6);
  float2 along = ba / size;
  float2 q = float2(dot(p - (a + b) * 0.5, along), dot(p - a, float2(-along.y, along.x)));
  return boxDistance(q, float2(size * 0.5, halfWidth), 0);
}

float cross2(float2 a, float2 b) {
  return a.x * b.y - a.y * b.x;
}

float triangleDistance(float2 p, float2 a, float2 b, float2 c) {
  float edge = min(min(segmentDistance(p, a, b), segmentDistance(p, b, c)), segmentDistance(p, c, a));
  float winding = sign(cross2(b - a, c - a));
  bool inside = cross2(b - a, p - a) * winding > 0 && cross2(c - b, p - b) * winding > 0 && cross2(a - c, p - c) * winding > 0;
  return inside ? -edge : edge;
}

/// Distance out of the sector that starts at `start` and spans `sweep` clockwise.
float sectorDistance(float2 p, float start, float sweep) {
  if (sweep >= 2 * PI - 1e-4) return -1e6;
  float middle = start + sweep * 0.5;
  float turn = atan2(p.y, p.x) - middle;
  turn -= 2 * PI * round(turn / (2 * PI));
  return length(p) * sin(clamp(abs(turn) - sweep * 0.5, -PI * 0.5, PI * 0.5));
}

float bulletDistance(float2 p, float w) {
  if (p.x < 0) return length(p) - w;
  return (p.x + 2 * (abs(p.y) - w)) / sqrt(5.0);
}

float flickDistance(float2 p, float w) {
  float2 tip = TIP * w;
  return min(length(p) - w, triangleDistance(p, float2(0, -1.5 * w), tip, float2(-tip.x, tip.y)));
}

/// Unsigned distance to the part of the flick outline drawn so far. Each stage runs from 0 to 1.
float flickOutline(float2 p, float w, float3 stage) {
  float2 tip = TIP * w;
  float2 tail = float2(0, -1.5 * w);
  float d = segmentDistance(p, tail, lerp(tail, tip, stage.x));
  if (stage.y > 0) {
    float sweep = PI * 1.4 * stage.y;
    float middle = -PI * 0.2 + sweep * 0.5;
    float turn = atan2(p.y, p.x) - middle;
    turn -= 2 * PI * round(turn / (2 * PI));
    float end = clamp(turn, -sweep * 0.5, sweep * 0.5) + middle;
    d = min(d, length(p - w * float2(cos(end), sin(end))));
  }
  if (stage.z > 0) {
    float2 left = float2(-tip.x, tip.y);
    d = min(d, segmentDistance(p, left, lerp(left, tail, stage.z)));
  }
  return d;
}

/* ---- Coverage ------------------------------------------------------------ */

float fill(float d, float scale) {
  return saturate(0.5 - d * scale);
}

float stroke(float d, float halfWidth, float scale) {
  d = abs(d);
  return saturate(0.5 - (d - halfWidth) * scale) - saturate(0.5 - (d + halfWidth) * scale);
}

float erfApprox(float x) {
  float a = abs(x);
  float t = 1 + (0.278393 + (0.230389 + 0.078108 * a * a) * a) * a;
  t *= t;
  return sign(x) * (1 - 1 / (t * t));
}

float gaussianBand(float d, float halfWidth, float sigma) {
  float unit = 1 / (sigma * 1.41421356);
  return 0.5 * (erfApprox((d + halfWidth) * unit) - erfApprox((d - halfWidth) * unit));
}

/* ---- Paint ---------------------------------------------------------------- */

float3 rotateHue(float3 color, float angle) {
  float s = sin(angle);
  float c = cos(angle);
  float3 weights = float3(0.213, 0.715, 0.072);
  float gray = dot(color, weights);
  float3 turned = float3(
    dot(color, float3(-0.213, -0.715, 0.928)),
    dot(color, float3(0.143, 0.140, -0.283)),
    dot(color, float3(-0.787, 0.715, 0.072)));
  return max(gray + c * (color - gray) + s * turned, 0);
}

float4 paint(Pixel i) {
  float t = 0;
  uint kind = i.mode.y;
  if (kind == 0) return i.color0;
  if (kind == 1 || kind == 2) {
    float2 axis = i.axis.zw - i.axis.xy;
    t = saturate(dot(i.at - i.axis.xy, axis) / max(dot(axis, axis), 1e-9));
  } else {
    t = saturate(length(i.at - i.axis.xy) / max(i.axis.z, 1e-6));
  }
  if (kind == 1 || kind == 3) return lerp(i.color0, i.color1, t);
  float4 ramp = ramps.SampleLevel(smooth, float2((t * 255 + 0.5) / 256, (i.mode.z + 0.5) / 256), 0);
  return float4(ramp.rgb, ramp.a * i.color0.a);
}

float4 shade(Pixel i) {
  float scale = i.origin.w;
  float2 p = i.at;
  float2 dx = ddx(p);
  float2 dy = ddy(p);
  float coverage = 0;
  float4 color = 0;
  uint shape = i.mode.x;

  if (shape == 7) {
    float2 uv = lerp(i.p1.xy, i.p1.zw, (p - i.p0.xy) / (i.p0.zw - i.p0.xy));
    float2 texels = (i.p1.zw - i.p1.xy) / (i.p0.zw - i.p0.xy);
    float4 texel = image.SampleGrad(smooth, uv, dx * texels, dy * texels);
    if (i.axis.y != 0) texel.rgb = rotateHue(texel.rgb, i.axis.y);
    float2 halfSize = (i.p0.zw - i.p0.xy) * 0.5;
    coverage = fill(boxDistance(p - i.p0.xy - halfSize, halfSize, i.axis.x), scale);
    float4 result = float4(texel.rgb * i.color0.rgb, texel.a) * i.color0.a * coverage * i.origin.z;
    return i.mode.w ? float4(result.rgb, 0) : result;
  }

  if (shape == 15) {
    float sigma = max(i.p1.y * scale, 0.5);
    float level = max(log2(sigma) - 0.5, 0);
    float3 sum = 0;
    float total = 0;
    for (int y = -2; y <= 2; y++) {
      for (int x = -2; x <= 2; x++) {
        float weight = exp(-0.4 * (x * x + y * y));
        sum += image.SampleLevel(smooth, (i.position.xy + float2(x, y) * sigma * 0.9) / viewport, level).rgb * weight;
        total += weight;
      }
    }
    coverage = fill(boxDistance(p - i.p0.xy, i.p0.zw, i.p1.x), scale) * i.origin.z;
    return float4(lerp(sum / total, i.color0.rgb, i.color0.a), 1) * coverage;
  }

  if (shape == 6) {
    float2 uv = lerp(i.p1.xy, i.p1.zw, (p - i.p0.xy) / (i.p0.zw - i.p0.xy));
    float raw = glyphs.SampleLevel(smooth, uv, 0).r;
    if (raw <= 0) return 0;
    color = paint(i);
    float alpha = color.a * textCoverage(raw, i.contrast) * i.origin.z;
    return float4(color.rgb * alpha, i.mode.w ? 0 : alpha);
  }

  color = paint(i);
  if (shape == 0) {
    coverage = fill(boxDistance(p - i.p0.xy, i.p0.zw, i.p1.x), scale);
  } else if (shape == 1) {
    coverage = stroke(boxDistance(p - i.p0.xy, i.p0.zw, i.p1.x), i.p1.y, scale);
  } else if (shape == 2) {
    p -= i.p0.xy;
    coverage = stroke(length(p) - i.p0.z, i.p0.w, scale) * fill(sectorDistance(p, i.p1.x, i.p1.y), scale);
  } else if (shape == 3) {
    p -= i.p0.xy;
    coverage = fill(max(length(p) - i.p0.z, sectorDistance(p, i.p1.x, i.p1.y)), scale);
  } else if (shape == 4) {
    if (i.p1.y > 0) coverage = stroke(segmentDistance(p, i.p0.xy, i.p0.zw), i.p1.x, scale);
    else coverage = fill(buttDistance(p, i.p0.xy, i.p0.zw, i.p1.x), scale);
  } else if (shape == 5) {
    coverage = fill(triangleDistance(p, i.p0.xy, i.p0.zw, i.p1.xy), scale);
  } else if (shape == 8) {
    float d = boxDistance(p - i.p0.xy, i.p0.zw, i.p1.x);
    coverage = 0.5 - 0.5 * erfApprox(d / (i.p1.y * 1.41421356));
  } else if (shape == 9) {
    float d = bulletDistance(p, i.p0.x);
    coverage = i.p0.y > 0 ? stroke(d, i.p0.y, scale) : fill(d, scale);
  } else if (shape == 10) {
    float d = flickDistance(p, i.p0.x);
    coverage = i.p0.y > 0 ? stroke(d, i.p0.y, scale) : fill(d, scale);
  } else if (shape == 11) {
    coverage = stroke(flickOutline(p, i.p0.x, i.p1.xyz), i.p0.y, scale);
  } else if (shape == 13) {
    float d = min(segmentDistance(p, i.p0.xy, i.p0.zw), segmentDistance(p, i.p0.zw, i.p1.xy));
    coverage = stroke(d, i.p1.z, scale);
  } else if (shape == 14) {
    coverage = gaussianBand(length(p) - i.p0.x, i.p0.y, i.p0.z);
  } else if (shape == 12) {
    p -= i.p0.xy;
    float turn = atan2(p.y, p.x) - i.p1.x;
    turn -= 2 * PI * floor(turn / (2 * PI));
    float u = turn / i.p1.y;
    if (u <= 1) {
      float halfWidth = i.p0.w * sqrt(u);
      coverage = saturate(0.5 - (abs(length(p) - i.p0.z) - halfWidth) * scale) * saturate(halfWidth * scale * 2);
      float4 a = i.color0;
      float4 b = i.color1;
      if (u < 0.55) color = float4(b.rgb, 0.35 * u / 0.55);
      else if (u < 0.85) color = lerp(float4(b.rgb, 0.35), float4(a.rgb, 0.85), (u - 0.55) / 0.3);
      else color = lerp(float4(a.rgb, 0.85), 1, (u - 0.85) / 0.15);
    }
  }

  float alpha = color.a * coverage * i.origin.z;
  return float4(color.rgb * alpha, i.mode.w ? 0 : alpha);
}

float4 ps(Pixel i) : SV_Target {
  float2 halfSize = (i.mask.zw - i.mask.xy) * 0.5;
  return shade(i) * fill(boxDistance(i.flat - i.mask.xy - halfSize, halfSize, i.radius), 1);
}
