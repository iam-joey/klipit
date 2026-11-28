// The slice of Canvas2D this library uses. A browser's CanvasRenderingContext2D and
// @napi-rs/canvas's context both fit it, so the same drawing runs in the editor and in the export.

export interface Metrics {
  width: number;
  fontBoundingBoxAscent: number;
  fontBoundingBoxDescent: number;
}

export interface Canvas2D {
  font: string;
  fillStyle: string | CanvasGradient | CanvasPattern;
  strokeStyle: string | CanvasGradient | CanvasPattern;
  lineWidth: number;
  lineJoin: CanvasLineJoin;
  textAlign: CanvasTextAlign;
  textBaseline: CanvasTextBaseline;
  globalAlpha: number;
  shadowColor: string;
  shadowBlur: number;
  shadowOffsetX: number;
  shadowOffsetY: number;
  save(): void;
  restore(): void;
  translate(x: number, y: number): void;
  scale(x: number, y: number): void;
  rotate(angle: number): void;
  transform(a: number, b: number, c: number, d: number, e: number, f: number): void;
  /** A sticker picture: whatever the canvas takes as an image (a browser's Image, @napi-rs/canvas's Image). */
  drawImage(image: any, x: number, y: number, width: number, height: number): void; // eslint-disable-line @typescript-eslint/no-explicit-any
  clearRect(x: number, y: number, width: number, height: number): void;
  fillText(text: string, x: number, y: number): void;
  strokeText(text: string, x: number, y: number): void;
  measureText(text: string): Metrics;
  beginPath(): void;
  roundRect(x: number, y: number, width: number, height: number, radius: number | number[]): void;
  rect(x: number, y: number, width: number, height: number): void;
  moveTo(x: number, y: number): void;
  lineTo(x: number, y: number): void;
  bezierCurveTo(x1: number, y1: number, x2: number, y2: number, x: number, y: number): void;
  arc(x: number, y: number, radius: number, start: number, end: number): void;
  closePath(): void;
  clip(): void;
  /** `evenodd` leaves out what lies inside a shape drawn inside another: a hole. */
  fill(rule?: CanvasFillRule): void;
  stroke(): void;
  lineCap: CanvasLineCap;
  createLinearGradient(x0: number, y0: number, x1: number, y1: number): CanvasGradient;
  createRadialGradient(x0: number, y0: number, r0: number, x1: number, y1: number, r1: number): CanvasGradient;
}
