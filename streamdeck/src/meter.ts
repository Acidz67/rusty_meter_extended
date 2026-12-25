import { EventEmitter } from "node:events";
import WebSocket from "ws";

export const DEFAULT_PORT = 9750;

const REQUEST_TIMEOUT_MS = 3000;
const RECONNECT_MIN_MS = 500;
const RECONNECT_MAX_MS = 5000;

export type Reading = {
	text: string;
	unit: string;
	value: number | null;
	overload: boolean;
};

/** The snapshot RustyMeter pushes on connect and after every change. */
export type MeterState = {
	connected: boolean;
	read_only: boolean;
	control_enabled: boolean;
	is_psu: boolean;
	mode: string;
	modes: { mode: string; label: string }[];
	reading: Reading | null;
};

type Pending = {
	resolve: () => void;
	reject: (error: Error) => void;
	timer: NodeJS.Timeout;
};

/**
 * One reconnecting WebSocket to the RustyMeter window, shared by every key.
 * Emits "change" when the state arrives or the connection is lost.
 */
export class MeterClient extends EventEmitter<{ change: [] }> {
	/** Latest state, or undefined while RustyMeter cannot be reached. */
	state: MeterState | undefined;

	#port = DEFAULT_PORT;
	#socket: WebSocket | undefined;
	#retry: NodeJS.Timeout | undefined;
	#retryDelay = RECONNECT_MIN_MS;
	#nextId = 1;
	#pending = new Map<number, Pending>();

	/** Connects to the given port, dropping a connection to any other. */
	connect(port: number): void {
		if (this.#socket && port === this.#port) {
			return;
		}
		this.#port = port;
		this.#retryDelay = RECONNECT_MIN_MS;
		this.#drop();
		this.#open();
	}

	setMode(mode: string): Promise<void> {
		const socket = this.#socket;
		if (socket?.readyState !== WebSocket.OPEN) {
			return Promise.reject(new Error(`RustyMeter is not reachable on port ${this.#port}`));
		}
		const id = this.#nextId++;
		return new Promise((resolve, reject) => {
			const timer = setTimeout(() => {
				this.#pending.delete(id);
				reject(new Error("RustyMeter did not answer"));
			}, REQUEST_TIMEOUT_MS);
			this.#pending.set(id, { resolve, reject, timer });
			socket.send(JSON.stringify({ id, op: "set_mode", mode }));
		});
	}

	#open(): void {
		clearTimeout(this.#retry);
		const socket = new WebSocket(`ws://127.0.0.1:${this.#port}/ws`, { handshakeTimeout: 3000 });
		this.#socket = socket;
		socket.on("open", () => (this.#retryDelay = RECONNECT_MIN_MS));
		socket.on("message", (data) => this.#receive(data.toString()));
		// "close" always follows "error", so the retry is scheduled there.
		socket.on("error", () => {});
		socket.on("close", () => {
			if (this.#socket !== socket) {
				return;
			}
			this.#drop();
			this.#retry = setTimeout(() => this.#open(), this.#retryDelay);
			this.#retryDelay = Math.min(this.#retryDelay * 2, RECONNECT_MAX_MS);
		});
	}

	#drop(): void {
		clearTimeout(this.#retry);
		const socket = this.#socket;
		this.#socket = undefined;
		socket?.terminate();
		for (const { reject, timer } of this.#pending.values()) {
			clearTimeout(timer);
			reject(new Error("The connection to RustyMeter closed"));
		}
		this.#pending.clear();
		this.state = undefined;
		this.emit("change");
	}

	#receive(text: string): void {
		let message;
		try {
			message = JSON.parse(text);
		} catch {
			return;
		}
		if (message?.type === "state") {
			this.state = message;
			this.emit("change");
		} else if (message?.type === "response") {
			const pending = this.#pending.get(message.id);
			if (!pending) {
				return;
			}
			this.#pending.delete(message.id);
			clearTimeout(pending.timer);
			if (message.ok) {
				pending.resolve();
			} else {
				pending.reject(new Error(message.error ?? "RustyMeter refused the change"));
			}
		}
	}
}

/** Short reason why modes cannot be switched now, or undefined when they can. */
export function blockedReason(state: MeterState | undefined): string | undefined {
	if (!state) return "App offline";
	if (!state.connected) return "No meter";
	if (state.is_psu) return "Is a PSU";
	if (state.read_only) return "Read only";
	if (!state.control_enabled) return "Control off";
	return undefined;
}
