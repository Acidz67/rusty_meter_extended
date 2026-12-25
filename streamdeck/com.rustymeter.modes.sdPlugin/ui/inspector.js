// Loads and saves the fields of a settings page. A field names its setting in
// data-setting (this key) or data-global (every key). Checkboxes that share a
// data-list are saved as an array.
let socket, uuid, context, action;
let settings = {};
let globals = {};

const send = (event, target, payload) =>
	socket.send(JSON.stringify({ event, context: target, ...(target === context && { action }), ...(payload && { payload }) }));

function show() {
	for (const el of document.querySelectorAll("[data-setting], [data-global]")) {
		const value = el.dataset.global ? globals[el.dataset.global] : settings[el.dataset.setting];
		if (value === undefined) continue;
		if (el.type === "checkbox") el.checked = value;
		else el.value = value;
	}
	for (const el of document.querySelectorAll("[data-list]")) {
		el.checked = (settings[el.dataset.list] ?? []).includes(el.value);
	}
}

function save(event) {
	const el = event.target;
	if (el.dataset.global) {
		if (!el.value || !el.checkValidity()) return;
		globals = { ...globals, [el.dataset.global]: Number(el.value) };
		send("setGlobalSettings", uuid, globals);
		return;
	}
	if (el.dataset.list) {
		const checked = document.querySelectorAll(`[data-list="${el.dataset.list}"]:checked`);
		settings = { ...settings, [el.dataset.list]: Array.from(checked, (box) => box.value) };
	} else if (el.dataset.setting) {
		settings = { ...settings, [el.dataset.setting]: el.type === "checkbox" ? el.checked : el.value };
	}
	send("setSettings", context, settings);
}

// Called by Stream Deck when the settings page opens.
window.connectElgatoStreamDeckSocket = (port, pluginUUID, registerEvent, info, actionInfo) => {
	uuid = pluginUUID;
	({ context, action } = JSON.parse(actionInfo));
	settings = JSON.parse(actionInfo).payload.settings;
	show();
	socket = new WebSocket(`ws://127.0.0.1:${port}`);
	socket.onopen = () => {
		socket.send(JSON.stringify({ event: registerEvent, uuid }));
		send("getGlobalSettings", uuid);
	};
	socket.onmessage = ({ data }) => {
		const message = JSON.parse(data);
		if (message.event === "didReceiveGlobalSettings") globals = message.payload.settings;
		else if (message.event === "didReceiveSettings") settings = message.payload.settings;
		else return;
		show();
	};
	document.addEventListener("change", save);
};
