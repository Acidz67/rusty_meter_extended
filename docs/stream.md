# Stream WebSocket

`ws://127.0.0.1:9750/ws` while **Menu → OBS / Stream Deck → Serve the OBS overlay and WebSocket** is on. All messages are JSON text.

## State

Sent on connect and after every change, at most about 30 times per second. While the window is minimized the rate drops to about 10 per second.

```json
{
  "type": "state", "v": 1,
  "connected": true, "meter": "OWON XDM1041",
  "read_only": false, "control_enabled": true, "is_psu": false, "recording": false,
  "mode": "Vdc", "mode_label": "VDC", "modes": [{ "mode": "Vdc", "label": "VDC" }],
  "range": "auto", "auto_range": true, "ranges": ["auto", "50mV"],
  "rate": "Slow", "rates": ["Slow", "Medium", "Fast"],
  "reading": { "text": "12.3450", "unit": "VDC", "value": 12.345, "overload": false, "color": "#00ffff" },
  "channels": [],
  "overlay": {}
}
```

- `reading` is `null` when there is no measurement. `text` and `unit` are what the window shows, `value` is unscaled and `null` on overload.
- `channels` holds the same object once for a meter, and three times (V, I, P) for a power supply.
- `modes` lists what the connected meter supports. For a power supply it is empty, `mode` is empty and `mode_label` is `CV`, `CC` or similar.
- `overlay` is what the OBS page should show.

## Commands

```json
{ "id": 1, "op": "set_mode", "mode": "Vac" }
{ "id": 2, "op": "set_range", "range": "auto" }
{ "id": 3, "op": "set_rate", "rate": "Fast" }
```

Modes: `Vdc Vac Adc Aac Res Fres Cap Freq Per Duty Diod Cont Temp`.

Every command is answered with the same `id`:

```json
{ "type": "response", "id": 1, "ok": true, "result": {} }
{ "type": "response", "id": 1, "ok": false, "error": "control is off. ..." }
```

Commands need **Allow mode changes**. The new mode also arrives as a state message.

## Who can connect

Only programs on the same computer. A connection with an `Origin` header is refused unless it comes from the page RustyMeter serves; pages opened from disk can read but not send commands.
