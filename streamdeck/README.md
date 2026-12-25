# RustyMeter for Stream Deck

Switch the multimeter mode in RustyMeter from an Elgato Stream Deck.

- **Meter Mode** switches to one mode. The key turns amber while the meter is in that mode and shows the live reading.
- **Next Mode** steps through the modes you tick in its settings, or through every mode the meter has.

A key says why it cannot switch: `App offline`, `No meter`, `Is a PSU`, `Read only` (Victor meters), `Control off` or `Not on meter`.

## Install

Needs Stream Deck 7.1 or newer on Windows 10+ or macOS 12+.

1. Open `com.rustymeter.modes.streamDeckPlugin`. Stream Deck asks to install it.
2. In RustyMeter, open **Menu → OBS / Stream Deck**. Tick **Serve the OBS overlay and WebSocket on 127.0.0.1** and **Allow mode changes (Stream Deck: mode, range, rate)**.
3. Drag **Meter Mode** onto a key and pick a mode.

The plugin connects to `127.0.0.1:9750`. If you change the port in RustyMeter, change it in the settings of any key; it applies to all of them.

## Build

Needs Node.js 24.

    npm install
    npm test        # runs the plugin between a simulated Stream Deck and RustyMeter
    npm run pack    # writes dist/com.rustymeter.modes.streamDeckPlugin

To work on it with Stream Deck installed, run `npm run build`, then `npx streamdeck link com.rustymeter.modes.sdPlugin`.
