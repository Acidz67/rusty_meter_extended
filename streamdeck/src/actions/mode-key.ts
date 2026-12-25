import streamDeck, {
	type DidReceiveSettingsEvent,
	type KeyAction,
	type KeyDownEvent,
	SingletonAction,
	type WillAppearEvent,
	type WillDisappearEvent,
} from "@elgato/streamdeck";
import type { JsonObject } from "@elgato/utils";

import type { MeterClient } from "../meter";
import { type Face, renderKey } from "../render";

/** Readings can arrive 30 times a second. Keys are redrawn at most 5 times. */
const REDRAW_MS = 200;

type Key<T extends JsonObject> = { action: KeyAction<T>; settings: T; image?: string };

/** Shared by both actions: tracks visible keys and redraws them from the meter state. */
export abstract class ModeKeyAction<T extends JsonObject> extends SingletonAction<T> {
	#keys = new Map<string, Key<T>>();
	#redraw: NodeJS.Timeout | undefined;

	constructor(protected readonly meter: MeterClient) {
		super();
		meter.on("change", () => {
			this.#redraw ??= setTimeout(() => {
				this.#redraw = undefined;
				for (const key of this.#keys.values()) {
					this.#draw(key);
				}
			}, REDRAW_MS);
		});
	}

	protected abstract face(settings: T): Face;
	/** The mode a press switches to, or undefined when there is none. */
	protected abstract target(settings: T): string | undefined;

	override onWillAppear(ev: WillAppearEvent<T>): void {
		if (ev.action.isKey()) {
			const key = { action: ev.action, settings: ev.payload.settings };
			this.#keys.set(ev.action.id, key);
			this.#draw(key);
		}
	}

	override onWillDisappear(ev: WillDisappearEvent<T>): void {
		this.#keys.delete(ev.action.id);
	}

	override onDidReceiveSettings(ev: DidReceiveSettingsEvent<T>): void {
		const key = this.#keys.get(ev.action.id);
		if (key) {
			key.settings = ev.payload.settings;
			this.#draw(key);
		}
	}

	override async onKeyDown(ev: KeyDownEvent<T>): Promise<void> {
		try {
			const mode = this.target(ev.payload.settings);
			if (!mode) {
				throw new Error("There is no mode to switch to");
			}
			await this.meter.setMode(mode);
		} catch (error) {
			streamDeck.logger.warn(`Mode change failed: ${(error as Error).message}`);
			await ev.action.showAlert();
		}
	}

	#draw(key: Key<T>): void {
		const image = renderKey(this.face(key.settings));
		if (image !== key.image) {
			key.image = image;
			void key.action.setImage(image);
		}
	}
}
