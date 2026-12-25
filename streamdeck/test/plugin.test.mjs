// Runs the built plugin as Stream Deck would, between a simulated Stream Deck
// and a simulated RustyMeter window.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { after, before, test } from "node:test";
import { setTimeout as sleep } from "node:timers/promises";
import { WebSocketServer } from "ws";

const SET = "com.rustymeter.modes.set";
const NEXT = "com.rustymeter.modes.next";
const MODES = ["Vdc", "Vac", "Res", "Cont"];

let deck, server, plugin, meter, meterPort;
const sent = []; // events the plugin sent to Stream Deck
const requests = []; // requests the plugin sent to RustyMeter
let origin;
const state = {
	type: "state", v: 1, connected: true, meter: "OWON XDM1041", read_only: false, control_enabled: true, is_psu: false,
	mode: "Vdc", mode_label: "VDC", modes: MODES.map((mode) => ({ mode, label: mode })),
	range: "auto", auto_range: true, ranges: ["auto"], rate: "Slow", rates: ["Slow"],
	reading: { text: "12.345", unit: "VDC", value: 12.345, overload: false },
};

const push = (change = {}) => {
	Object.assign(state, change);
	for (const client of meter.clients) client.send(JSON.stringify(state));
};

function startMeter(port) {
	meter = new WebSocketServer({ host: "127.0.0.1", port, path: "/ws" });
	meter.on("connection", (socket, request) => {
		origin = request.headers.origin;
		socket.send(JSON.stringify(state));
		socket.on("message", (data) => {
			const request = JSON.parse(data);
			requests.push(request);
			const ok = state.control_enabled;
			socket.send(JSON.stringify({ type: "response", id: request.id, ok, ...(ok ? { result: {} } : { error: "control is off" }) }));
			if (ok) setTimeout(() => push({ mode: request.mode }), 50);
		});
	});
	return once(meter, "listening");
}

const toPlugin = (message) => deck.send(JSON.stringify(message));
const key = (event, action, context, settings = {}) =>
	toPlugin({ event, action, context, device: "dev", payload: { settings, resources: {}, controller: "Keypad", coordinates: { column: 0, row: 0 }, isInMultiAction: false } });
const image = (context) => {
	const last = sent.findLast((m) => m.event === "setImage" && m.context === context);
	return last && decodeURIComponent(last.payload.image);
};
async function until(check, what) {
	for (let i = 0; i < 100; i++) {
		if (check()) return;
		await sleep(50);
	}
	assert.fail(`timed out: ${what}`);
}

before(async () => {
	await startMeter(0);
	meterPort = meter.address().port;
	server = new WebSocketServer({ host: "127.0.0.1", port: 0 });
	await once(server, "listening");
	const info = {
		application: { font: "Arial", language: "en", platform: "windows", platformVersion: "10", version: "7.1.0.0" },
		colors: {}, devicePixelRatio: 2, plugin: { uuid: "com.rustymeter.modes", version: "1.0.0.0" },
		devices: [{ id: "dev", name: "Deck", size: { columns: 5, rows: 3 }, type: 0 }],
	};
	plugin = spawn(process.execPath, ["bin/plugin.js", "-port", server.address().port, "-pluginUUID", "PLUGIN", "-registerEvent", "registerPlugin", "-info", JSON.stringify(info)],
		{ cwd: new URL("../com.rustymeter.modes.sdPlugin", import.meta.url), stdio: "inherit" });
	[deck] = await once(server, "connection");
	deck.on("message", (data) => {
		const message = JSON.parse(data);
		sent.push(message);
		if (message.event === "getGlobalSettings") {
			toPlugin({ event: "didReceiveGlobalSettings", id: message.id, payload: { settings: { port: meterPort } } });
		}
	});
	await until(() => meter.clients.size === 1, "plugin connects to RustyMeter");
});

after(() => {
	plugin.kill();
	server.close();
	deck.terminate();
	meter.close();
	for (const client of meter.clients) client.terminate();
});

test("the active mode is lit with its reading, others are not", async () => {
	key("willAppear", SET, "vdc", { mode: "Vdc" });
	key("willAppear", SET, "vac", { mode: "Vac" });
	key("willAppear", SET, "cap", { mode: "Cap" });
	await until(() => image("vdc")?.includes("12.345 VDC"), "reading on the active key");
	assert.match(image("vdc"), /#ffb02e/);
	assert.doesNotMatch(image("vac"), /#ffb02e/);
	assert.match(image("cap"), /Not on meter/);
	assert.equal(origin, undefined);
});

test("a press switches the mode and moves the light", async () => {
	key("keyDown", SET, "vac", { mode: "Vac" });
	await until(() => image("vac").includes("#ffb02e"), "Vac lights up");
	assert.deepEqual({ ...requests.at(-1), id: 0 }, { id: 0, op: "set_mode", mode: "Vac" });
	assert.doesNotMatch(image("vdc"), /#ffb02e/);
});

test("quick presses of Next Mode step through the chosen modes in order", async () => {
	const settings = { modes: ["Vdc", "Vac", "Cont"] };
	key("willAppear", NEXT, "next", settings);
	requests.length = 0;
	for (let i = 0; i < 3; i++) key("keyDown", NEXT, "next", settings);
	await until(() => requests.length === 3, "three requests");
	assert.deepEqual(requests.map((r) => r.mode), ["Cont", "Vdc", "Vac"]);
});

test("a refused change shows an alert and the reason", async () => {
	push({ control_enabled: false });
	await until(() => image("vdc").includes("Control off"), "reason on key");
	key("keyDown", SET, "vdc", { mode: "Vdc" });
	await until(() => sent.some((m) => m.event === "showAlert" && m.context === "vdc"), "alert");
	push({ control_enabled: true });
});

test("fast readings are drawn at most five times a second", async () => {
	await sleep(300);
	const count = () => sent.filter((m) => m.event === "setImage" && m.context === "vac").length;
	push({ mode: "Vac" });
	const start = count();
	for (let i = 0; i < 30; i++) {
		push({ reading: { ...state.reading, text: `${i}` } });
		await sleep(33);
	}
	const drawn = count() - start;
	assert.ok(drawn >= 3 && drawn <= 7, `${drawn} draws in about one second`);
});

test("closing RustyMeter is shown, and reopening it reconnects", async () => {
	const closed = once(meter, "close");
	meter.close();
	for (const client of meter.clients) client.terminate();
	await closed;
	await until(() => image("vac").includes("App offline"), "offline");
	await startMeter(meterPort);
	await until(() => image("vac").includes("#ffb02e"), "reconnected");
});
