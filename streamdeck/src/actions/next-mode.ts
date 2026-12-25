import { action } from "@elgato/streamdeck";

import { blockedReason } from "../meter";
import { type Face, formatReading } from "../render";
import { ModeKeyAction } from "./mode-key";

type Settings = { modes?: string[]; showReading?: boolean };

/** How long a press counts as the current mode before the meter confirms it. */
const PENDING_MS = 1500;

/** Steps through the chosen modes and shows the one the meter is in. */
@action({ UUID: "com.rustymeter.modes.next" })
export class NextMode extends ModeKeyAction<Settings> {
	#last: { mode: string; at: number } | undefined;

	protected override target({ modes = [] }: Settings): string | undefined {
		const state = this.meter.state;
		const available = state?.modes.map((m) => m.mode) ?? [];
		const cycle = modes.length ? available.filter((mode) => modes.includes(mode)) : available;
		if (!cycle.length) {
			return undefined;
		}
		// Quick presses step on from the last request, not from a state that has yet to catch up.
		const pending = this.#last && Date.now() - this.#last.at < PENDING_MS;
		const current = pending ? this.#last!.mode : state!.mode;
		const mode = cycle[(cycle.indexOf(current) + 1) % cycle.length];
		this.#last = { mode, at: Date.now() };
		return mode;
	}

	protected override face({ showReading = true }: Settings): Face {
		const state = this.meter.state;
		const blocked = blockedReason(state);
		const footer = blocked ?? (showReading ? formatReading(state!.reading) : "Next");
		const mode = state?.connected && !state.is_psu ? state.mode : "Mode";
		return { mode, active: false, enabled: !blocked, footer };
	}
}
