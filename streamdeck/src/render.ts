import type { Reading } from "./meter";
import { modeFace } from "./modes";

export type Face = {
	mode: string;
	active: boolean;
	enabled: boolean;
	footer?: string;
};

const escape = (text: string) =>
	text.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]!);

/** Draws a 144x144 key. The active mode is a filled amber key. */
export function renderKey({ mode, active, enabled, footer = "" }: Face): string {
	const { symbol, caption } = modeFace(mode);
	const background = active ? "#ffb02e" : "#1b1f24";
	const color = active ? "#14171a" : enabled ? "#ffffff" : "#6b737c";
	const text = (value: string, y: number, size: number) =>
		`<text x="72" y="${y}" font-size="${size}" font-family="Arial, Helvetica, sans-serif" font-weight="bold" text-anchor="middle" fill="${color}">${escape(value)}</text>`;
	// Long readings shrink to stay inside the key.
	const footerSize = Math.min(24, Math.floor(210 / Math.max(footer.length, 1)));
	const svg =
		`<svg xmlns="http://www.w3.org/2000/svg" width="144" height="144" viewBox="0 0 144 144">` +
		`<rect width="144" height="144" fill="${background}"/>` +
		text(symbol, 64, symbol.length > 3 ? 36 : 54) +
		text(caption, 96, 24) +
		text(footer, 130, footerSize) +
		`</svg>`;
	return `data:image/svg+xml,${encodeURIComponent(svg)}`;
}

export function formatReading(reading: Reading | null): string {
	if (!reading) return "";
	return reading.overload ? "OL" : `${reading.text} ${reading.unit}`;
}
