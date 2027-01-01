// ui/src/apps/catalog/components/CatalogDialogs.tsx
// Consolidated dialog rendering for CatalogEditor

import { useTranslation } from "react-i18next";
import { useCatalogEditorStore } from "../../../stores/catalogEditorStore";
import SignalEditDialog from "../dialogs/SignalEditDialog";
import MuxEditDialog from "../dialogs/MuxEditDialog";
import ChecksumEditDialog from "../dialogs/ChecksumEditDialog";
import UnsavedChangesDialog from "../../../dialogs/UnsavedChangesDialog";
import NewCatalogDialog from "../dialogs/NewCatalogDialog";
import AddMuxCaseDialog from "../dialogs/AddMuxCaseDialog";
import EditMuxCaseDialog from "../dialogs/EditMuxCaseDialog";
import AddNodeDialog from "../dialogs/AddNodeDialog";
import EditNodeDialog from "../dialogs/EditNodeDialog";
import ConfirmDeleteDialog from "../../../dialogs/ConfirmDeleteDialog";
import ExportCatalogDialog from "../dialogs/ExportCatalogDialog";
import ValidationErrorsDialog from "../dialogs/ValidationErrorsDialog";
import UnifiedConfigDialog from "../dialogs/UnifiedConfigDialog";
import TunnelEditDialog from "../dialogs/TunnelEditDialog";
import UdsEntryDialog from "../dialogs/UdsEntryDialog";
import UdsConfigDialog from "../dialogs/UdsConfigDialog";
import { udsEntryAt } from "../udsForms";
import { frameByKey } from "../../../utils/catalogFrames";
import type { TomlNode, ChecksumAlgorithm } from "../types";
import { hasFrames } from "../model";
import type { SignalFields, MuxFields } from "../../../types/catalogEdit";
import type { CatalogHandlers } from "../hooks/useCatalogHandlers";

type Props = {
  // Signal editing
  editingSignal: boolean;
  currentIdForSignal: string | null;
  currentSignalPath: string[];
  selectedNode: TomlNode | null;
  catalogContent: string;
  signalFields: SignalFields;
  setSignalFields: (fields: SignalFields) => void;
  editingSignalIndex: number | null;
  setEditingSignal: (v: boolean) => void;

  // Mux editing
  editingMux: boolean;
  currentMuxPath: string[];
  isAddingNestedMux: boolean;
  isEditingExistingMux: boolean;
  muxFields: MuxFields;
  setMuxFields: (fields: MuxFields) => void;
  setEditingMux: (v: boolean) => void;

  // Export dialog
  showExportDialog: boolean;
  setShowExportDialog: (v: boolean) => void;
  catalogPath: string | null;

  // Handlers
  handlers: CatalogHandlers;
};

export default function CatalogDialogs({
  editingSignal,
  currentIdForSignal,
  currentSignalPath,
  selectedNode,
  catalogContent,
  signalFields,
  setSignalFields,
  editingSignalIndex,
  setEditingSignal,
  editingMux,
  currentMuxPath,
  isAddingNestedMux,
  isEditingExistingMux,
  muxFields,
  setMuxFields,
  setEditingMux,
  showExportDialog,
  setShowExportDialog,
  catalogPath,
  handlers,
}: Props) {
  const { t } = useTranslation("catalog");
  // Store selectors for dialog state
  const dialogs = useCatalogEditorStore((s) => s.ui.dialogs);
  const dialogPayload = useCatalogEditorStore((s) => s.ui.dialogPayload);
  const validationErrors = useCatalogEditorStore((s) => s.validation.errors);
  const validationNotes = useCatalogEditorStore((s) => s.validation.notes);
  const validationIsValid = useCatalogEditorStore((s) => s.validation.isValid);
  const clearValidation = useCatalogEditorStore((s) => s.clearValidation);
  const closeDialog = useCatalogEditorStore((s) => s.closeDialog);
  const setDialogPayload = useCatalogEditorStore((s) => s.setDialogPayload);

  const metaFields = useCatalogEditorStore((s) => s.forms.meta);
  const setMetaFields = useCatalogEditorStore((s) => s.setMetaForm);
  const caseValue = useCatalogEditorStore((s) => s.forms.muxCaseValue);
  const setCaseValue = useCatalogEditorStore((s) => s.setMuxCaseValue);
  const caseNotes = useCatalogEditorStore((s) => s.forms.muxCaseNotes);
  const setCaseNotes = useCatalogEditorStore((s) => s.setMuxCaseNotes);
  const nodeName = useCatalogEditorStore((s) => s.forms.nodeName);
  const setNodeName = useCatalogEditorStore((s) => s.setNodeName);
  const nodeNotes = useCatalogEditorStore((s) => s.forms.nodeNotes);
  const setNodeNotes = useCatalogEditorStore((s) => s.setNodeNotes);
  const nodeDeviceAddress = useCatalogEditorStore((s) => s.forms.nodeDeviceAddress);
  const setNodeDeviceAddress = useCatalogEditorStore((s) => s.setNodeDeviceAddress);
  const nodeUnreadableAddress = useCatalogEditorStore((s) => s.forms.nodeUnreadableAddress);
  const showNodeDeviceAddress = useCatalogEditorStore((s) => !!s.tree.catalog?.modbus || hasFrames(s.tree.catalog, "modbus"));
  const serialEncoding = useCatalogEditorStore((s) => s.forms.serialEncoding);
  const setSerialEncoding = useCatalogEditorStore((s) => s.setSerialEncoding);
  const modbusDeviceAddress = useCatalogEditorStore((s) => s.forms.modbusDeviceAddress);
  const setModbusDeviceAddress = useCatalogEditorStore((s) => s.setModbusDeviceAddress);
  const modbusRegisterBase = useCatalogEditorStore((s) => s.forms.modbusRegisterBase);
  const setModbusRegisterBase = useCatalogEditorStore((s) => s.setModbusRegisterBase);
  const canDefaultEndianness = useCatalogEditorStore((s) => s.forms.canDefaultEndianness);
  const setCanDefaultEndianness = useCatalogEditorStore((s) => s.setCanDefaultEndianness);
  const canDefaultInterval = useCatalogEditorStore((s) => s.forms.canDefaultInterval);
  const setCanDefaultInterval = useCatalogEditorStore((s) => s.setCanDefaultInterval);
  const catalog = useCatalogEditorStore((s) => s.tree.catalog);
  const availablePeers = useCatalogEditorStore((s) => s.ui.availablePeers);
  const { tunnelFrameKey, udsEntryTarget } = dialogPayload;
  const nodeNamed = (name: string | null) => catalog?.nodes?.find((n) => n.name === name);
  const editedNode = nodeNamed(dialogPayload.editingNodeOriginalName);
  const editsAddress = editedNode?.deviceAddress != null || editedNode?.unreadableAddress != null;

  return (
    <>
      <UnsavedChangesDialog
        isOpen={dialogs.unsavedChanges}
        onCancel={handlers.handleCancelLeave}
        onConfirmLeave={handlers.handleConfirmLeave}
      />

      <SignalEditDialog
        open={editingSignal && !!currentIdForSignal}
        ownerPath={currentSignalPath}
        fields={signalFields}
        setFields={setSignalFields}
        editingIndex={editingSignalIndex}
        onCancel={() => setEditingSignal(false)}
        onSave={handlers.handleSaveSignal}
      />

      <MuxEditDialog
        open={editingMux}
        currentMuxPath={currentMuxPath}
        isAddingNestedMux={isAddingNestedMux}
        isEditingExistingMux={isEditingExistingMux}
        fields={muxFields}
        setFields={setMuxFields}
        onCancel={() => setEditingMux(false)}
        onSave={handlers.handleSaveMux}
      />

      <AddMuxCaseDialog
        open={dialogs.addMuxCase}
        caseValue={caseValue}
        setCaseValue={setCaseValue}
        caseNotes={caseNotes}
        setCaseNotes={setCaseNotes}
        validationErrors={validationErrors}
        clearValidation={clearValidation}
        onCancel={() => {
          closeDialog("addMuxCase");
          setCaseNotes("");
          clearValidation();
        }}
        onAdd={handlers.handleSaveCase}
      />

      <EditMuxCaseDialog
        open={dialogs.editMuxCase}
        caseValue={caseValue}
        setCaseValue={setCaseValue}
        caseNotes={caseNotes}
        setCaseNotes={setCaseNotes}
        validationErrors={validationErrors}
        clearValidation={clearValidation}
        onCancel={() => {
          closeDialog("editMuxCase");
          setCaseValue("");
          setCaseNotes("");
          setDialogPayload({ editingCaseMuxPath: null, editingCaseOriginalValue: null });
          clearValidation();
        }}
        onSave={handlers.handleSaveEditCase}
      />

      <NewCatalogDialog
        open={dialogs.newCatalog}
        metaFields={metaFields}
        setMetaFields={setMetaFields}
        canDefaultEndianness={canDefaultEndianness ?? "little"}
        setCanDefaultEndianness={setCanDefaultEndianness}
        canDefaultInterval={canDefaultInterval}
        setCanDefaultInterval={setCanDefaultInterval}
        modbusDeviceAddress={modbusDeviceAddress}
        setModbusDeviceAddress={setModbusDeviceAddress}
        modbusRegisterBase={modbusRegisterBase}
        setModbusRegisterBase={setModbusRegisterBase}
        serialEncoding={serialEncoding}
        setSerialEncoding={setSerialEncoding}
        validationErrors={validationErrors}
        onCancel={() => closeDialog("newCatalog")}
        onCreate={handlers.handleCreateNewCatalog}
      />

      <AddNodeDialog
        open={dialogs.addNode}
        nodeName={nodeName}
        setNodeName={setNodeName}
        nodeNotes={nodeNotes}
        setNodeNotes={setNodeNotes}
        showDeviceAddress={showNodeDeviceAddress}
        deviceAddress={nodeDeviceAddress}
        setDeviceAddress={setNodeDeviceAddress}
        onCancel={() => {
          closeDialog("addNode");
          setNodeNotes("");
          setNodeDeviceAddress(undefined);
        }}
        onAdd={handlers.handleSaveNode}
      />

      <EditNodeDialog
        open={dialogs.editNode}
        nodeName={nodeName}
        setNodeName={setNodeName}
        nodeNotes={nodeNotes}
        setNodeNotes={setNodeNotes}
        showDeviceAddress={showNodeDeviceAddress || editsAddress}
        deviceAddress={nodeDeviceAddress}
        unreadableAddress={nodeUnreadableAddress}
        setDeviceAddress={setNodeDeviceAddress}
        validationErrors={validationErrors}
        clearValidation={clearValidation}
        onCancel={() => {
          closeDialog("editNode");
          setNodeName("");
          setNodeNotes("");
          setNodeDeviceAddress(undefined);
          setDialogPayload({ editingNodeOriginalName: null });
          clearValidation();
        }}
        onSave={handlers.handleSaveEditNode}
      />

      <ConfirmDeleteDialog
        open={dialogs.deleteCanFrame}
        title={t("deleteConfirm.canFrameTitle")}
        messageKey="catalog:deleteConfirm.canFrame"
        name={dialogPayload.idToDelete || undefined}
        onCancel={() => {
          closeDialog("deleteCanFrame");
          setDialogPayload({ idToDelete: null });
        }}
        onConfirm={handlers.handleConfirmDeleteId}
      />

      <ConfirmDeleteDialog
        open={dialogs.deleteSignal}
        title={t("deleteConfirm.signalTitle")}
        messageKey="catalog:deleteConfirm.signal"
        name={
          (dialogPayload.signalToDelete && dialogPayload.signalToDelete.name) || undefined
        }
        onCancel={() => {
          closeDialog("deleteSignal");
          setDialogPayload({ signalToDelete: null });
        }}
        onConfirm={handlers.confirmDeleteSignal}
      />

      <ConfirmDeleteDialog
        open={dialogs.deleteChecksum}
        title={t("deleteConfirm.checksumTitle")}
        messageKey="catalog:deleteConfirm.checksum"
        name={
          (dialogPayload.checksumToDelete && dialogPayload.checksumToDelete.name) || undefined
        }
        onCancel={() => {
          closeDialog("deleteChecksum");
          setDialogPayload({ checksumToDelete: null });
        }}
        onConfirm={handlers.confirmDeleteChecksum}
      />

      {dialogs.editChecksum && dialogPayload.checksumToEdit && (
        <ChecksumEditDialog
          open={dialogs.editChecksum}
          selectedNode={selectedNode as TomlNode}
          fields={{
            name: dialogPayload.checksumToEdit.checksum?.name || "",
            algorithm: (dialogPayload.checksumToEdit.checksum?.algorithm || "sum8") as ChecksumAlgorithm,
            startByte: dialogPayload.checksumToEdit.checksum?.startByte ?? 0,
            byteLength: dialogPayload.checksumToEdit.checksum?.byteLength ?? 1,
            endianness: dialogPayload.checksumToEdit.checksum?.endianness,
            calcStartByte: dialogPayload.checksumToEdit.checksum?.calcStartByte ?? 0,
            calcEndByte: dialogPayload.checksumToEdit.checksum?.calcEndByte ?? 1,
            notes: dialogPayload.checksumToEdit.checksum?.notes,
          }}
          setFields={(fields) => {
            setDialogPayload({
              checksumToEdit: {
                ...dialogPayload.checksumToEdit,
                checksum: fields,
              },
            });
          }}
          editingIndex={dialogPayload.checksumToEdit.index}
          onCancel={() => {
            closeDialog("editChecksum");
            setDialogPayload({ checksumToEdit: null });
          }}
          onSave={() => {
            const toEdit = dialogPayload.checksumToEdit;
            if (toEdit) {
              handlers.handleSaveChecksum(
                toEdit.checksum,
                toEdit.checksumsParentPath,
                toEdit.index
              );
            }
          }}
        />
      )}

      <ConfirmDeleteDialog
        open={dialogs.deleteNode}
        title={t("deleteConfirm.nodeTitle")}
        messageKey={nodeNamed(dialogPayload.nodeToDelete)?.device ? "catalog:deleteConfirm.nodeWithDevice" : "catalog:deleteConfirm.node"}
        name={dialogPayload.nodeToDelete || undefined}
        onCancel={() => {
          closeDialog("deleteNode");
          setDialogPayload({ nodeToDelete: null });
        }}
        onConfirm={handlers.handleConfirmDeleteNode}
      />

      <ConfirmDeleteDialog
        open={dialogs.deleteGeneric}
        title={t("common:actions.delete")}
        messageKey="catalog:deleteConfirm.generic"
        name={
          dialogPayload.genericLabel ||
          (dialogPayload.genericPathToDelete?.slice(-1)[0] ?? undefined)
        }
        onCancel={() => {
          closeDialog("deleteGeneric");
          setDialogPayload({ genericPathToDelete: null, genericLabel: null });
        }}
        onConfirm={handlers.handleConfirmDeleteGeneric}
      />

      <ExportCatalogDialog
        open={showExportDialog}
        catalogContent={catalogContent}
        currentFilename={catalogPath?.split("/").pop() || "catalog.toml"}
        onCancel={() => setShowExportDialog(false)}
        onExportComplete={() => setShowExportDialog(false)}
      />

      <ValidationErrorsDialog
        open={dialogs.validationErrors}
        errors={validationErrors}
        notes={validationNotes}
        isValid={validationIsValid}
        onClose={() => closeDialog("validationErrors")}
      />

      <UnifiedConfigDialog
        open={dialogs.config}
        onCancel={() => closeDialog("config")}
        onSave={handlers.handleSaveConfig}
      />

      {dialogs.tunnelEdit && tunnelFrameKey && (
        <TunnelEditDialog
          open={dialogs.tunnelEdit}
          frameKey={tunnelFrameKey}
          tunnel={frameByKey(catalog, "can", tunnelFrameKey)?.tunnel}
          availableNodes={availablePeers}
          onCancel={() => closeDialog("tunnelEdit")}
          onSave={(form) => handlers.handleSaveTunnel(tunnelFrameKey, form)}
        />
      )}

      {dialogs.udsEntryEdit && udsEntryTarget && (
        <UdsEntryDialog
          open={dialogs.udsEntryEdit}
          target={udsEntryTarget}
          entry={udsEntryAt(catalog, udsEntryTarget)}
          onCancel={() => closeDialog("udsEntryEdit")}
          onSave={(form) => handlers.handleSaveUdsEntry(udsEntryTarget, form)}
        />
      )}

      {dialogs.udsConfigEdit && (
        <UdsConfigDialog
          open={dialogs.udsConfigEdit}
          config={{ defaultByteOrder: catalog?.uds?.defaultByteOrder, dtcFormat: catalog?.uds?.dtcFormat }}
          onCancel={() => closeDialog("udsConfigEdit")}
          onSave={handlers.handleSaveUdsConfig}
        />
      )}

    </>
  );
}
