/* Shell layout helpers: app appearance zoom and restore clamps. No DOM access here; appearance.js applies
   the values to the document. */
export const ZOOM = {min: 90, max: 120, step: 5, default: 100};

/* A saved or requested zoom, clamped to 90-120% and snapped to the 5% steps the control offers. */
export function cleanZoom(v) {
 const n = Number(v);
 if (!Number.isFinite(n)) return ZOOM.default;
 return Math.min(ZOOM.max, Math.max(ZOOM.min, Math.round(n / ZOOM.step) * ZOOM.step));
}

export const zoomFactor = v => cleanZoom(v) / 100;

/* The logical page box behind CSS zoom: a W x H window shows W/z by H/z CSS pixels. */
export function zoomedViewport(percent, width, height) {
 const z = zoomFactor(percent);
 return {zoom: z, width: Math.max(0, width) / z, height: Math.max(0, height) / z};
}
