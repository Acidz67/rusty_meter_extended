/** What a key shows for each RustyMeter mode name. */
export const MODES = {
	Vdc: { symbol: "V", caption: "DC" },
	Vac: { symbol: "V", caption: "AC" },
	Adc: { symbol: "A", caption: "DC" },
	Aac: { symbol: "A", caption: "AC" },
	Res: { symbol: "Ω", caption: "Ohms" },
	Fres: { symbol: "Ω", caption: "4-wire" },
	Cap: { symbol: "F", caption: "Cap" },
	Freq: { symbol: "Hz", caption: "Freq" },
	Per: { symbol: "s", caption: "Period" },
	Duty: { symbol: "%", caption: "Duty" },
	Diod: { symbol: "Di", caption: "Diode" },
	Cont: { symbol: "•))", caption: "Cont" },
	Temp: { symbol: "°C", caption: "Temp" },
} as const;

export type ModeName = keyof typeof MODES;

export function modeFace(mode: string): { symbol: string; caption: string } {
	return MODES[mode as ModeName] ?? { symbol: mode, caption: "" };
}
