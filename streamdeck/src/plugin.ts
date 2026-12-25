import streamDeck from "@elgato/streamdeck";

import { NextMode } from "./actions/next-mode";
import { SetMode } from "./actions/set-mode";
import { DEFAULT_PORT, MeterClient } from "./meter";

type GlobalSettings = { port?: number };

const meter = new MeterClient();
const connect = ({ port }: GlobalSettings) => meter.connect(port ?? DEFAULT_PORT);

streamDeck.actions.registerAction(new SetMode(meter));
streamDeck.actions.registerAction(new NextMode(meter));
streamDeck.settings.onDidReceiveGlobalSettings<GlobalSettings>((ev) => connect(ev.settings));

await streamDeck.connect();
connect(await streamDeck.settings.getGlobalSettings<GlobalSettings>());
