// ui/src/apps/catalog/hooks/handlers/useFrameHandlers.ts
// Frame, node, and config operations for catalog editor

import i18n from "../../../../i18n";
import { useCatalogEditorStore } from "../../../../stores/catalogEditorStore";
import {
  saveFrameToml,
  deleteFrameToml,
  addNodeToml,
  editNodeToml,
  deleteNodeToml,
  deleteTomlAtPath,
  metaOp,
  deleteOp,
  canConfigOp,
  serialConfigOp,
  modbusConfigOp,
} from "../../editorOps";
import { editCatalogOps, validateFrameWs } from "../../../../api/catalog";
import type { EditOp } from "../../../../types/catalogEdit";
import type { FrameEditFields } from "../../views/FrameEditView";
import { createDefaultFrameFields, frameEditFieldsFor, frameFieldsOf, frameKeyOf, ownExtended } from "../../views/frameEditUtils";
import { frameAt } from "../../model";
import type { NodeDef, Protocol } from "../../../../types/catalogModel";
import { showRefusal } from "./refusal";

export interface UseFrameHandlersParams {
  frameFields?: FrameEditFields;
  editingFrameOriginalKey?: string | null;
  setEditingFrame?: (v: boolean) => void;
  setFrameFields?: (v: FrameEditFields) => void;
  setEditingFrameOriginalKey?: (v: string | null) => void;
}

export function useFrameHandlers({
  frameFields,
  editingFrameOriginalKey,
  setEditingFrame,
  setFrameFields,
  setEditingFrameOriginalKey,
}: UseFrameHandlersParams) {
  const catalogContent = useCatalogEditorStore((s) => s.content.toml);
  const catalog = useCatalogEditorStore((s) => s.tree.catalog);
  const setToml = useCatalogEditorStore((s) => s.setToml);

  const forms = useCatalogEditorStore((s) => s.forms);
  const { nodeName, nodeNotes, nodeDeviceAddress, nodeUnreadableAddress } = forms;
  const setNodeName = useCatalogEditorStore((s) => s.setNodeName);
  const setNodeNotes = useCatalogEditorStore((s) => s.setNodeNotes);
  const setNodeDeviceAddress = useCatalogEditorStore((s) => s.setNodeDeviceAddress);

  const dialogPayload = useCatalogEditorStore((s) => s.ui.dialogPayload);
  const availablePeers = useCatalogEditorStore((s) => s.ui.availablePeers);
  const openDialog = useCatalogEditorStore((s) => s.openDialog);
  const closeDialog = useCatalogEditorStore((s) => s.closeDialog);
  const setDialogPayload = useCatalogEditorStore((s) => s.setDialogPayload);

  const setValidation = useCatalogEditorStore((s) => s.setValidation);
  const clearValidation = useCatalogEditorStore((s) => s.clearValidation);
  const setSelectedPath = useCatalogEditorStore((s) => s.setSelectedPath);
  const selectedPath = useCatalogEditorStore((s) => s.tree.selectedPath);

  // ============================================================================
  // Frames
  // ============================================================================

  const handleDeleteId = (idKey: string) => {
    setDialogPayload({ idToDelete: idKey });
    openDialog("deleteCanFrame");
  };

  const handleConfirmDeleteId = async () => {
    if (!dialogPayload.idToDelete) return;

    try {
      const newContent = await deleteFrameToml(catalogContent, "can", dialogPayload.idToDelete);
      setToml(newContent);
      closeDialog("deleteCanFrame");
      setDialogPayload({ idToDelete: null });
      setSelectedPath(null);
    } catch (error) {
      console.error("Failed to delete ID:", error);
      setValidation([{ field: "canid", message: i18n.t("catalog:errors.deleteId") }]);
    }
  };

  const openFrameEditor = (fields: FrameEditFields, originalKey: string | null) => {
    if (!setEditingFrame || !setFrameFields || !setEditingFrameOriginalKey) return;
    setFrameFields(fields);
    setEditingFrameOriginalKey(originalKey);
    setEditingFrame(true);
    setSelectedPath(null);
    clearValidation();
  };

  const handleAddFrame = (protocol: Protocol = "can", seed?: { transmitter?: string; nodeAddress?: number; node?: string }) => {
    const fields = createDefaultFrameFields(protocol);
    if (seed?.transmitter) fields.base.transmitter = seed.transmitter;
    if (seed?.nodeAddress !== undefined && fields.config.protocol === "modbus") fields.config.node_address = seed.nodeAddress;
    if (seed?.node && fields.config.protocol === "uds") fields.config.node = seed.node;
    openFrameEditor(fields, null);
  };

  const handleEditFrame = (node: { path: string[] }) => {
    const frame = frameAt(catalog, node.path);
    if (frame) openFrameEditor(frameEditFieldsFor(frame, catalog), frame.key);
  };

  const handleSaveFrame = async () => {
    if (!frameFields || !setEditingFrame) return;

    const frameKey = frameKeyOf(frameFields);
    if (!frameKey) {
      setValidation([{ field: "frame", message: i18n.t("catalog:errors.frameIdRequired") }]);
      openDialog("validationErrors");
      return;
    }

    const sameProtocol = (catalog?.frames ?? []).filter((f) => f.protocol === frameFields.protocol);
    const cfg = frameFields.config;
    // A UDS frame's rules are the edit op's own: it refuses what `validate` would report.
    const allErrors = cfg.protocol === "uds" ? [] : await validateFrameWs({
      protocol: cfg.protocol,
      key: frameKey,
      length: frameFields.base.length,
      transmitter: frameFields.base.transmitter,
      interval: frameFields.base.interval,
      maxLength: frameFields.protocol === "can" ? 64 : 256,
      extended: cfg.protocol === "can" ? cfg.extended : undefined,
      defaultExtended: catalog?.can?.defaultExtended ?? undefined,
      registerNumber: cfg.protocol === "modbus" ? cfg.register_number : undefined,
      nodeAddress: cfg.protocol === "modbus" ? cfg.node_address : undefined,
      registerType: cfg.protocol === "modbus" ? cfg.register_type : undefined,
      existingKeys: sameProtocol.map((f) => f.key),
      existingFrames: cfg.protocol === "can" ? sameProtocol.map((f) => ({ key: f.key, extended: ownExtended(f) })) : undefined,
      originalKey: editingFrameOriginalKey ?? undefined,
      availablePeers,
    });

    if (allErrors.length > 0) {
      setValidation(allErrors);
      openDialog("validationErrors");
      return;
    }

    try {
      setToml(await saveFrameToml(catalogContent, frameFields.protocol, frameKey, frameFieldsOf(frameFields), editingFrameOriginalKey ?? null));
      setEditingFrame(false);
      if (setEditingFrameOriginalKey) setEditingFrameOriginalKey(null);
      clearValidation();
    } catch (error) {
      showRefusal("frame", error);
    }
  };

  const handleDeleteFrame = async (protocol: Protocol, key: string) => {
    try {
      const newContent = await deleteFrameToml(catalogContent, protocol, key);
      setToml(newContent);
      setSelectedPath(null);
    } catch (error) {
      console.error("Failed to delete frame:", error);
      setValidation([{ field: "frame", message: i18n.t("catalog:errors.deleteFrame") }]);
    }
  };

  const handleCancelFrameEdit = () => {
    if (setEditingFrame) setEditingFrame(false);
    if (setEditingFrameOriginalKey) setEditingFrameOriginalKey(null);
    clearValidation();
  };

  // ============================================================================
  // Node operations
  // ============================================================================

  const handleRequestDeleteNode = (nodeNameToDelete: string) => {
    setDialogPayload({ nodeToDelete: nodeNameToDelete });
    openDialog("deleteNode");
  };

  const handleConfirmDeleteNode = async () => {
    const nodeNameToDelete = dialogPayload.nodeToDelete;
    if (!nodeNameToDelete) return;

    try {
      const newContent = await deleteNodeToml(catalogContent, nodeNameToDelete);
      setToml(newContent);
      setSelectedPath(null);
    } catch (error) {
      console.error("Failed to delete node:", error);
      setValidation([{ field: "node", message: i18n.t("catalog:errors.deleteNode") }]);
    } finally {
      closeDialog("deleteNode");
      setDialogPayload({ nodeToDelete: null });
    }
  };

  const handleAddNode = () => {
    setNodeName("");
    setNodeNotes("");
    setNodeDeviceAddress(undefined);
    openDialog("addNode");
  };

  const handleSaveNode = async () => {
    if (!nodeName.trim()) return;

    try {
      const notesToSave = nodeNotes.trim() || undefined;
      const newContent = await addNodeToml(catalogContent, nodeName, notesToSave, nodeDeviceAddress);
      setToml(newContent);
      closeDialog("addNode");
      setNodeName("");
      setNodeNotes("");
      setNodeDeviceAddress(undefined);
    } catch (error) {
      console.error("Failed to add node:", error);
    }
  };

  const handleEditNode = ({ name, notes, deviceAddress, unreadableAddress }: NodeDef) => {
    setDialogPayload({ editingNodeOriginalName: name });
    setNodeName(name);
    setNodeNotes(notes?.join("\n") ?? "");
    setNodeDeviceAddress(deviceAddress ?? undefined, unreadableAddress ?? undefined);
    openDialog("editNode");
  };

  const handleSaveEditNode = async () => {
    if (!nodeName.trim()) return;

    const originalName = dialogPayload.editingNodeOriginalName;
    if (!originalName) return;

    try {
      const notesToSave = nodeNotes.trim() || undefined;
      const original = catalog?.nodes?.find((n) => n.name === originalName);
      const address = nodeDeviceAddress ?? null;
      const keepsAddress = nodeUnreadableAddress !== undefined
        || (original?.unreadableAddress == null && address === (original?.deviceAddress ?? null));
      const { toml: newContent, success, error } = await editNodeToml(
        catalogContent,
        originalName,
        nodeName,
        notesToSave,
        keepsAddress ? undefined : address
      );

      if (!success) {
        setValidation([{ field: "node", message: error || i18n.t("catalog:errors.editNode") }]);
        return;
      }

      setToml(newContent);
      closeDialog("editNode");
      setNodeName("");
      setNodeNotes("");
      setNodeDeviceAddress(undefined);
      setDialogPayload({ editingNodeOriginalName: null });
      clearValidation();

      if (originalName !== nodeName && selectedPath) {
        const newPath = ["node", nodeName];
        setSelectedPath(newPath);
      }
    } catch (error) {
      console.error("Failed to edit node:", error);
      setValidation([{ field: "node", message: i18n.t("catalog:errors.editNode") }]);
    }
  };

  // ============================================================================
  // Generic delete
  // ============================================================================

  const handleRequestDeleteGeneric = (path: string[], label?: string) => {
    setDialogPayload({ genericPathToDelete: path, genericLabel: label || null });
    openDialog("deleteGeneric");
  };

  const handleConfirmDeleteGeneric = async () => {
    const path = dialogPayload.genericPathToDelete;
    if (!path) return;
    try {
      const newContent = await deleteTomlAtPath(catalogContent, path);
      setToml(newContent);
      setSelectedPath(null);
    } catch (error) {
      console.error("Failed to delete item:", error);
      setValidation([{ field: "generic", message: i18n.t("catalog:errors.deleteItem") }]);
    } finally {
      closeDialog("deleteGeneric");
      setDialogPayload({ genericPathToDelete: null, genericLabel: null });
    }
  };

  // ============================================================================
  // Protocol config operations
  // ============================================================================

  /** Meta plus each enabled protocol's config; a disabled one is deleted. */
  const handleSaveConfig = async (enabledConfigs: { can: boolean; serial: boolean; modbus: boolean }) => {
    const ops: EditOp[] = [metaOp(forms.meta)];
    ops.push(
      enabledConfigs.can
        ? canConfigOp({
            defaultByteOrder: forms.canDefaultEndianness,
            defaultInterval: forms.canDefaultInterval,
            defaultExtended: forms.canDefaultExtended,
            defaultFd: forms.canDefaultFd,
            frameIdMask: forms.canFrameIdMask,
            fields: Object.fromEntries(
              forms.canHeaderFields.map((f) => [f.name, { mask: f.mask, shift: f.shift, format: f.format }]),
            ),
          })
        : deleteOp(["meta", "can"]),
    );
    ops.push(
      enabledConfigs.serial
        ? serialConfigOp({
            encoding: forms.serialEncoding,
            byteOrder: forms.serialByteOrder,
            headerLength: forms.serialHeaderLength,
            frameIdMask: catalog?.serial?.frameIdMask ?? undefined,
            minFrameLength: catalog?.serial?.minFrameLength ?? undefined,
            fields: Object.fromEntries(
              forms.serialHeaderFields.map((f) => [f.name, { mask: f.mask, startByte: f.startByte, bytes: f.bytes, byteOrder: f.endianness, format: f.format }]),
            ),
            checksum: forms.serialChecksum ?? undefined,
          })
        : deleteOp(["meta", "serial"]),
    );
    ops.push(
      enabledConfigs.modbus
        ? modbusConfigOp({
            deviceAddress: catalog?.modbus?.deviceAddress,
            registerBase: forms.modbusRegisterBase,
            defaultInterval: forms.modbusDefaultInterval,
            defaultByteOrder: forms.modbusDefaultByteOrder,
            defaultWordOrder: forms.modbusDefaultWordOrder,
          })
        : deleteOp(["meta", "modbus"]),
    );

    try {
      setToml(await editCatalogOps(catalogContent, ops));
      closeDialog("config");
      clearValidation();
    } catch (error) {
      showRefusal("config", error);
    }
  };

  return {
    handleDeleteId,
    handleConfirmDeleteId,
    handleAddFrame,
    handleEditFrame,
    handleSaveFrame,
    handleDeleteFrame,
    handleCancelFrameEdit,

    // Node operations
    handleRequestDeleteNode,
    handleConfirmDeleteNode,
    handleAddNode,
    handleSaveNode,
    handleEditNode,
    handleSaveEditNode,

    // Generic delete
    handleRequestDeleteGeneric,
    handleConfirmDeleteGeneric,

    // Unified config operations
    handleSaveConfig,
  };
}
