// Ansicht `#/standby`: die Bühne der Standby-Ablage, ein durchsichtiges Fenster über der
// ganzen Arbeitsfläche des Monitors mit den Agentenfenstern. Links parken Langläufer,
// rechts Brachliegendes (docs/DESIGN.md, „Standby-Ablage“).
//
// Rust kennt Zeiger und Fenster und schickt, was wo liegt (deck://standby). Die Ansicht
// zeichnet nur und meldet den Druck auf Marke, Karte oder Griff (standby_grab); danach
// folgt Rust dem Zeiger selbst. Die Bühne nimmt den Zeiger nirgends an außer dort.

import type { StandbyGrip } from "../../bindings/StandbyGrip";
import type { StandbyOutline } from "../../bindings/StandbyOutline";
import { isNative } from "../../ipc";
import { useSettings, useStandby } from "../../ipc/hooks";
import { langFromSetting } from "../../logic/i18n";
import { toneOf, type Scheme } from "../../logic/palette";
import { GRIP, gripBox, outlineBox } from "../../logic/standby";
import { useScheme } from "../useScheme";
import { grabHandler } from "./grab";
import { StandbyCardHost } from "./StandbyCard";
import { StandbySide } from "./StandbySide";
import "../../styles/standby.css";

function Outline({ outline, scheme }: { outline: StandbyOutline; scheme: Scheme }) {
  const tone = toneOf(outline.status, scheme);
  const box = outlineBox(outline);
  return (
    <div
      className="standby-outline"
      aria-hidden="true"
      style={{
        width: box.width,
        height: box.height,
        translate: `${box.left}px ${box.top}px`,
        borderColor: tone.pig,
        background: `color-mix(in srgb, ${tone.fill} 45%, transparent)`,
      }}
    />
  );
}

function Grip({ grip }: { grip: StandbyGrip }) {
  return (
    <div
      className="standby-grip"
      style={{ ...gripBox(grip), paddingTop: GRIP.top }}
      onPointerDown={grabHandler(grip.slot, "grid")}
    >
      <i style={{ width: GRIP.width, height: GRIP.height }} />
    </div>
  );
}

export function StandbyView() {
  const view = useStandby();
  const [settings] = useSettings();
  const lang = langFromSetting(settings?.language);
  const scheme = useScheme();

  const stage = (
    <div className="standby-stage" data-dragging={view?.dragging || undefined}>
      {view && (
        <>
          {view.outline && <Outline outline={view.outline} scheme={scheme} />}
          {view.grip && <Grip grip={view.grip} />}
          <StandbySide side="left" view={view.left} scheme={scheme} lang={lang} />
          <StandbySide side="right" view={view.right} scheme={scheme} lang={lang} />
          <StandbyCardHost card={view.card} scheme={scheme} />
        </>
      )}
    </div>
  );

  if (isNative()) return stage;
  // Im Browser: die Bühne über der Ersatzfläche, Szenen über ?standby=… (mockStandby.ts).
  return <div className="mock-stage">{stage}</div>;
}
