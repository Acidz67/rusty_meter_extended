import { action } from "@elgato/streamdeck";

import { blockedReason } from "../meter";
import { type Face, formatReading } from "../render";
import { ModeKeyAction } from "./mode-key";

type Settings = { mode?: string; showReading?: boolean };

/** Switches to one fixed mode and lights up while the meter is in it. */
@action({ UUID: "com.rustymeter.modes.set" })
export class SetMode extends ModeKeyAction<Settings> {
	protected override target({ mode = "Vdc" }: Settings): string {
		return mode;
	}

	protected override face({ mode = "Vdc", showReading = true }: Settings): Face {
		const state = this.meter.state;
		const blocked = blockedReason(state);
		const active = !!state?.connected && !state.is_psu && state.mode === mode;
		const supported = !!state?.modes.some((m) => m.mode === mode);
		let footer = blocked ?? (supported ? "" : "Not on meter");
		if (active && showReading) {
			footer = formatReading(state.reading);
		}
		return { mode, active, enabled: !blocked && supported, footer };
	}
}
