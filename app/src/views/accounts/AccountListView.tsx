// Ansicht `#/accounts`: das Fenster der Kontenliste. Rust zeigt und verbirgt es
// (deck://account-list) und legt es unter das Panel; der Inhalt ist die Bühne.

import { useAccountListOpen } from "../../ipc/hooks";
import { AccountListStage } from "./AccountListStage";

export function AccountListView() {
  return <AccountListStage open={useAccountListOpen()} />;
}
