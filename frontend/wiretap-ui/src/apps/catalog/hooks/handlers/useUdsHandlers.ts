// ui/src/apps/catalog/hooks/handlers/useUdsHandlers.ts
// Tunnels and the UDS tables

import i18n from "../../../../i18n";
import { useCatalogEditorStore, type UdsEntryTarget } from "../../../../stores/catalogEditorStore";
import { editCatalogOps } from "../../../../api/catalog";
import { removeTunnelOp, tunnelOp, udsConfigOp, udsEntryOp } from "../../editorOps";
import { tunnelFieldsOf, udsEntryFieldsOf, udsKeyOf, type TunnelForm, type UdsEntryForm } from "../../udsForms";
import type { EditOp, UdsConfigFields, UdsTableName } from "../../../../types/catalogEdit";
import { showRefusal } from "./refusal";

type Dialog = "tunnelEdit" | "udsEntryEdit" | "udsConfigEdit";

export function useUdsHandlers() {
  const setToml = useCatalogEditorStore((s) => s.setToml);
  const openDialog = useCatalogEditorStore((s) => s.openDialog);
  const closeDialog = useCatalogEditorStore((s) => s.closeDialog);
  const setDialogPayload = useCatalogEditorStore((s) => s.setDialogPayload);

  /** All or nothing; a refusal is shown and leaves the dialog open. */
  const apply = async (field: string, ops: () => Promise<EditOp[]> | EditOp[], done?: Dialog) => {
    try {
      const toml = useCatalogEditorStore.getState().content.toml;
      setToml(await editCatalogOps(toml, await ops()));
      if (done) closeDialog(done);
    } catch (error) {
      showRefusal(field, error);
    }
  };

  const handleEditTunnel = (frameKey: string) => {
    setDialogPayload({ tunnelFrameKey: frameKey });
    openDialog("tunnelEdit");
  };

  const handleSaveTunnel = (frameKey: string, form: TunnelForm) =>
    apply("tunnel", async () => [tunnelOp(frameKey, await tunnelFieldsOf(form))], "tunnelEdit");

  const handleRemoveTunnel = (frameKey: string) => apply("tunnel", () => [removeTunnelOp(frameKey)]);

  const handleEditUdsEntry = (target: UdsEntryTarget) => {
    setDialogPayload({ udsEntryTarget: target });
    openDialog("udsEntryEdit");
  };

  /** A changed key moves the entry: the old one is removed in the same pass. */
  const handleSaveUdsEntry = ({ node, table, key: previous }: UdsEntryTarget, form: UdsEntryForm) =>
    apply(
      "uds",
      () => {
        const key = udsKeyOf(form.key);
        if (key === null) throw new Error(i18n.t("catalog:uds.keyRequired"));
        const moved = previous !== null && previous !== key ? [udsEntryOp(node, table, previous, null)] : [];
        return [...moved, udsEntryOp(node, table, key, udsEntryFieldsOf(form))];
      },
      "udsEntryEdit",
    );

  const handleRemoveUdsEntry = (node: string | null, table: UdsTableName, key: number) =>
    apply("uds", () => [udsEntryOp(node, table, key, null)]);

  const handleSaveUdsConfig = (config: UdsConfigFields) => apply("uds", () => [udsConfigOp(config)], "udsConfigEdit");

  return {
    handleEditTunnel,
    handleSaveTunnel,
    handleRemoveTunnel,
    handleEditUdsEntry,
    handleSaveUdsEntry,
    handleRemoveUdsEntry,
    handleEditUdsConfig: () => openDialog("udsConfigEdit"),
    handleSaveUdsConfig,
  };
}
