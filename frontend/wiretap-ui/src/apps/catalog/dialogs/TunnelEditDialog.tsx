// ui/src/apps/catalog/dialogs/TunnelEditDialog.tsx

import { useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import Dialog, { DialogBody, DialogFooter } from "../../../components/Dialog";
import { CheckboxField, FormField, Input, PrimaryButton, SecondaryButton, Select, Textarea } from "../../../components/forms";
import type { FrameTunnel } from "../../../types/catalogModel";
import { tunnelFormFor, type TunnelForm } from "../udsForms";
import { caption } from "../../../styles";

export type TunnelEditDialogProps = {
  open: boolean;
  frameKey: string;
  tunnel?: FrameTunnel | null;
  availableNodes: string[];
  onCancel: () => void;
  onSave: (form: TunnelForm) => void;
};

export default function TunnelEditDialog({ open, frameKey, tunnel, availableNodes, onCancel, onSave }: TunnelEditDialogProps) {
  const { t } = useTranslation("catalog");
  const [form, setForm] = useState<TunnelForm>(() => tunnelFormFor(tunnel));

  const set = (patch: Partial<TunnelForm>) => setForm({ ...form, ...patch });
  const text = (key: "peer" | "functional" | "address" | "peerAddress" | "deviceAddress" | "vendorFunctions", placeholder?: string) => (
    <Input size="lg" mono value={form[key]} placeholder={placeholder} onChange={(e) => set({ [key]: e.target.value })} />
  );
  const choice = <K extends "protocol" | "carries" | "addressing">(key: K, options: readonly TunnelForm[K][], label: (o: TunnelForm[K]) => string) => (
    <Select size="lg" value={form[key]} onChange={(e) => set({ [key]: e.target.value } as Partial<TunnelForm>)}>
      {options.map((o) => (
        <option key={o} value={o}>
          {label(o)}
        </option>
      ))}
    </Select>
  );
  const field = (label: string, control: ReactNode, hint?: string) => (
    <FormField label={t(label)}>
      {control}
      {hint && <p className={`${caption} mt-1`}>{t(hint)}</p>}
    </FormField>
  );
  const isoTp = form.protocol === "isoTp";

  return (
    <Dialog isOpen={open} onClose={onCancel} size="lg" title={t(tunnel ? "tunnel.editTitle" : "tunnel.addTitle", { key: frameKey })}>
      <DialogBody className="grid grid-cols-2 gap-4">
        {field("tunnel.protocol", choice("protocol", ["isoTp", "modbusRtu"], (p) => t(`tunnel.protocols.${p}`)))}
        {isoTp ? (
          <>
            {field("tunnel.peer", text("peer", "0x7E8"), "tunnel.peerHint")}
            {field("tunnel.carries", choice("carries", ["uds", "raw"], (p) => t(`tunnel.payloads.${p}`)))}
            {field(
              "tunnel.node",
              <Select size="lg" value={form.node} onChange={(e) => set({ node: e.target.value })}>
                <option value="">{t("canFrameView.none")}</option>
                {availableNodes.map((node) => (
                  <option key={node} value={node}>
                    {node}
                  </option>
                ))}
              </Select>,
            )}
            {field("tunnel.addressing", choice("addressing", ["normal", "extended", "mixed"], (a) => t(`tunnel.addressings.${a}`)))}
            {field("tunnel.functional", text("functional", "0x7DF"))}
            {form.addressing !== "normal" && (
              <>
                {field("tunnel.address", text("address", "F1"))}
                {field("tunnel.peerAddress", text("peerAddress"), "tunnel.peerAddressHint")}
              </>
            )}
          </>
        ) : (
          <>
            {field("tunnel.deviceAddress", text("deviceAddress"), "tunnel.deviceAddressHint")}
            {field("tunnel.vendorFunctions", text("vendorFunctions", "41 42"))}
            <CheckboxField
              label={t("tunnel.allowBroadcast")}
              checked={form.allowBroadcast}
              onChange={(allowBroadcast) => set({ allowBroadcast })}
            />
          </>
        )}
        <div className="col-span-2">
          {field("shared.notes", <Textarea size="lg" rows={2} value={form.notes} onChange={(e) => set({ notes: e.target.value })} />)}
        </div>
      </DialogBody>
      <DialogFooter>
        <SecondaryButton onClick={onCancel}>{t("common:actions.cancel")}</SecondaryButton>
        <PrimaryButton onClick={() => onSave(form)}>{t("editor.saveChanges")}</PrimaryButton>
      </DialogFooter>
    </Dialog>
  );
}
