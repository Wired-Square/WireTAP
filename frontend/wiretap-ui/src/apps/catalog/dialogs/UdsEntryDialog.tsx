// ui/src/apps/catalog/dialogs/UdsEntryDialog.tsx

import { useState } from "react";
import { useTranslation } from "react-i18next";
import Dialog, { DialogBody, DialogFooter } from "../../../components/Dialog";
import { FormField, Input, PrimaryButton, SecondaryButton, Select, Textarea } from "../../../components/forms";
import { caption } from "../../../styles";
import type { UdsEntryTarget } from "../../../stores/catalogEditorStore";
import type { UdsService } from "../../../generated/UdsService";
import { udsEntryFormFor, udsKeyOf, type UdsEntryForm } from "../udsForms";

export type UdsEntryDialogProps = {
  open: boolean;
  target: UdsEntryTarget;
  entry?: UdsService;
  onCancel: () => void;
  onSave: (form: UdsEntryForm) => void;
};

const SAFETY_CLASSES = ["readOnly", "stateChanging", "destructive"] as const;

export default function UdsEntryDialog({ open, target, entry, onCancel, onSave }: UdsEntryDialogProps) {
  const { t } = useTranslation("catalog");
  const { table, key, node } = target;
  const [form, setForm] = useState<UdsEntryForm>(() => udsEntryFormFor(table, key, entry));
  const set = (patch: Partial<UdsEntryForm>) => setForm({ ...form, ...patch });
  const where = node ?? t("uds.fileWide");

  return (
    <Dialog
      isOpen={open}
      onClose={onCancel}
      title={t(key === null ? "uds.addEntryTitle" : "uds.editEntryTitle", { table: t(`uds.tables.${table}`) })}
      subtitle={where}
    >
      <DialogBody className="space-y-4">
        <FormField label={t("uds.key")} required>
          <Input size="lg" mono value={form.key} placeholder={table === "dtc" ? "0x012345" : "0x03"} onChange={(e) => set({ key: e.target.value })} />
          <p className={`${caption} mt-1`}>{t("uds.keyHint")}</p>
        </FormField>
        <FormField label={t("uds.name")}>
          <Input size="lg" value={form.name} onChange={(e) => set({ name: e.target.value })} />
        </FormField>
        {table === "service" && (
          <FormField label={t("uds.safety")}>
            <Select size="lg" value={form.safety} onChange={(e) => set({ safety: e.target.value as UdsEntryForm["safety"] })}>
              <option value="">{t("uds.safetyUndeclared")}</option>
              {SAFETY_CLASSES.map((c) => (
                <option key={c} value={c}>
                  {t(`uds.safetyClass.${c}`)}
                </option>
              ))}
            </Select>
            <p className={`${caption} mt-1`}>{t("uds.declaredSafetyDescription")}</p>
          </FormField>
        )}
        <FormField label={t("shared.notes")}>
          <Textarea size="lg" rows={2} value={form.notes} onChange={(e) => set({ notes: e.target.value })} />
        </FormField>
      </DialogBody>
      <DialogFooter>
        <SecondaryButton onClick={onCancel}>{t("common:actions.cancel")}</SecondaryButton>
        <PrimaryButton onClick={() => onSave(form)} disabled={udsKeyOf(form.key) === null}>
          {t("editor.saveChanges")}
        </PrimaryButton>
      </DialogFooter>
    </Dialog>
  );
}
