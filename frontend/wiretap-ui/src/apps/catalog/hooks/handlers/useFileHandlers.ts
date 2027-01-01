// ui/src/apps/catalog/hooks/handlers/useFileHandlers.ts
// File I/O operations for catalog editor

import i18n from "../../../../i18n";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { useCatalogEditorStore } from "../../../../stores/catalogEditorStore";
import { openCatalogWithMigration, saveCatalogAtPath, pickCatalogToOpen, pickCatalogSavePath } from "../../io";
import { editCatalogOps, newCatalogFilename, validateCatalogWs, validateMetaWs } from "../../../../api/catalog";
import { metaOp, canConfigOp, modbusConfigOp, serialConfigOp, addNodeToml } from "../../editorOps";
import type { AppSettings } from "../../../../hooks/useSettings";
import type { ProtocolType } from "../../types";


export interface UseFileHandlersParams {
  settings: AppSettings | null | undefined;
  saveFrameIdFormat: "hex" | "decimal";
}

export function useFileHandlers({ settings, saveFrameIdFormat }: UseFileHandlersParams) {
  // Store selectors
  const catalogPath = useCatalogEditorStore((s) => s.file.path);
  const decoderDir = useCatalogEditorStore((s) => s.file.decoderDir);
  const hasUnsavedChanges = useCatalogEditorStore((s) => s.hasUnsavedChanges);
  const setDecoderDir = useCatalogEditorStore((s) => s.setDecoderDir);
  const openSuccess = useCatalogEditorStore((s) => s.openSuccess);
  const openSuccessMigrated = useCatalogEditorStore((s) => s.openSuccessMigrated);

  const catalogContent = useCatalogEditorStore((s) => s.content.toml);
  const saveSuccess = useCatalogEditorStore((s) => s.saveSuccess);

  const metaFields = useCatalogEditorStore((s) => s.forms.meta);
  const setMetaFields = useCatalogEditorStore((s) => s.setMetaForm);
  const seedConfigForms = useCatalogEditorStore((s) => s.seedConfigForms);

  // Protocol config fields from store
  const serialEncoding = useCatalogEditorStore((s) => s.forms.serialEncoding);
  const modbusDeviceAddress = useCatalogEditorStore((s) => s.forms.modbusDeviceAddress);
  const modbusRegisterBase = useCatalogEditorStore((s) => s.forms.modbusRegisterBase);
  const modbusDefaultInterval = useCatalogEditorStore((s) => s.forms.modbusDefaultInterval);
  const modbusDefaultByteOrder = useCatalogEditorStore((s) => s.forms.modbusDefaultByteOrder);
  const modbusDefaultWordOrder = useCatalogEditorStore((s) => s.forms.modbusDefaultWordOrder);
  const canDefaultEndianness = useCatalogEditorStore((s) => s.forms.canDefaultEndianness);
  const canDefaultInterval = useCatalogEditorStore((s) => s.forms.canDefaultInterval);
  const canDefaultExtended = useCatalogEditorStore((s) => s.forms.canDefaultExtended);
  const canDefaultFd = useCatalogEditorStore((s) => s.forms.canDefaultFd);

  const openDialog = useCatalogEditorStore((s) => s.openDialog);
  const closeDialog = useCatalogEditorStore((s) => s.closeDialog);
  const setValidation = useCatalogEditorStore((s) => s.setValidation);
  const clearValidation = useCatalogEditorStore((s) => s.clearValidation);
  const saveStart = useCatalogEditorStore((s) => s.saveStart);
  const saveError = useCatalogEditorStore((s) => s.saveError);

  // File operations
  const loadDefaultCatalog = async () => {
    if (!settings) return;
    setDecoderDir(settings.decoder_dir);
  };

  const handleNewCatalog = () => {
    seedConfigForms(null);
    setMetaFields({
      name: "",
      version: 1,
    });
    openDialog("newCatalog");
  };

  /**
   * Create a new catalog with the selected protocol config
   * @param selectedProtocol - The protocol type selected in NewCatalogDialog
   */
  const handleCreateNewCatalog = async (selectedProtocol: ProtocolType) => {
    const errors = await validateMetaWs(metaFields);
    if (errors.length > 0) {
      setValidation(errors);
      return;
    }

    try {
      const configOp =
        selectedProtocol === "can"
          ? canConfigOp({
              defaultByteOrder: canDefaultEndianness,
              defaultInterval: canDefaultInterval,
              defaultExtended: canDefaultExtended,
              defaultFd: canDefaultFd,
            })
          : selectedProtocol === "modbus"
            ? modbusConfigOp({
                registerBase: modbusRegisterBase,
                defaultInterval: modbusDefaultInterval,
                defaultByteOrder: modbusDefaultByteOrder,
                defaultWordOrder: modbusDefaultWordOrder,
              })
            : serialConfigOp({ encoding: serialEncoding });
      let content = await editCatalogOps("", [metaOp(metaFields), configOp]);
      if (selectedProtocol === "modbus") {
        // Seed a first slave node so registers have somewhere to live (the
        // device address now lives on the node, not [meta.modbus]).
        content = await addNodeToml(content, `Slave ${modbusDeviceAddress}`, undefined, modbusDeviceAddress);
      }

      const defaultPath = decoderDir
        ? `${decoderDir}/${await newCatalogFilename(metaFields.name, saveFrameIdFormat === "hex")}`
        : undefined;
      const savePath = await pickCatalogSavePath(defaultPath);
      if (savePath) {
        await saveCatalogAtPath(savePath, content);
        openSuccess(savePath, content);
        clearValidation();
        closeDialog("newCatalog");
      }
    } catch (error) {
      console.error("Failed to create new catalog:", error);
      setValidation([{ field: "meta", message: i18n.t("catalog:errors.createCatalog") }]);
    }
  };

  // Load a catalogue from disk, applying any schema migration: the migrated text
  // becomes the working buffer with the on-disk original as the diff baseline, so
  // the upgrade shows as a saveable diff (and raises the migration banner).
  const handleOpenPath = async (path: string) => {
    const { original, migration } = await openCatalogWithMigration(path);
    if (migration.changed) {
      openSuccessMigrated(path, original, migration.toml, migration.summary);
    } else {
      openSuccess(path, original, migration.unsupportedFormat);
    }
  };

  const handleOpenFile = async () => {
    try {
      const selected = await pickCatalogToOpen(decoderDir || undefined);
      if (selected) await handleOpenPath(selected);
    } catch (error) {
      console.error("Failed to open catalog:", error);
    }
  };

  const handleReload = async () => {
    if (!catalogPath) return;

    // Warn if there are unsaved changes
    const hasUnsaved = hasUnsavedChanges();
    if (hasUnsaved) {
      const confirmed = window.confirm(
        i18n.t("catalog:errors.reloadDiscards")
      );
      if (!confirmed) return;
    }

    try {
      await handleOpenPath(catalogPath);
    } catch (error) {
      console.error("Failed to reload catalog:", error);
    }
  };

  const handleSave = async () => {
    if (!catalogPath) return;

    saveStart();
    try {
      await saveCatalogAtPath(catalogPath, catalogContent);
      saveSuccess(catalogContent);
      console.log("Catalog saved successfully");
    } catch (error) {
      console.error("Failed to save catalog:", error);
      saveError(String(error));
    }
  };

  const handleValidate = async () => {
    if (!catalogContent) return;

    try {
      // Whole-catalogue validation is fully owned by the wslib-wiretap-catalogue crate
      // (including the serial-encoding-required rule).
      const result = await validateCatalogWs(catalogContent);
      setValidation(result.errors, result.valid, result.notes);
      openDialog("validationErrors");
    } catch (error) {
      console.error("Validation failed:", error);
      setValidation([{ field: "validation", message: String(error) }], false);
      openDialog("validationErrors");
    }
  };

  // Unsaved changes dialog
  const handleConfirmLeave = () => {
    closeDialog("unsavedChanges");
    getCurrentWebviewWindow().close();
  };

  const handleCancelLeave = () => {
    closeDialog("unsavedChanges");
  };

  return {
    loadDefaultCatalog,
    handleNewCatalog,
    handleCreateNewCatalog,
    handleOpenFile,
    handleOpenPath,
    handleReload,
    handleSave,
    handleValidate,
    handleConfirmLeave,
    handleCancelLeave,
  };
}
