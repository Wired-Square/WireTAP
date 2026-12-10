// ui/src/apps/catalog/dialogs/UdsConfigDialog.tsx

import { useState } from "react";
import { useTranslation } from "react-i18next";
import Dialog, { DialogBody, DialogFooter } from "../../../components/Dialog";
import { FormField, PrimaryButton, SecondaryButton, Select } from "../../../components/forms";
import type { UdsConfigFields } from "../../../types/catalogEdit";

export type UdsConfigDialogProps = {
  open: boolean;
  config: UdsConfigFields;
  onCancel: () => void;
  onSave: (config: UdsConfigFields) => void;
};

/** `[meta.uds]`'s own keys; unset is the decoder's default. */
export default function UdsConfigDialog({ open, config, onCancel, onSave }: UdsConfigDialogProps) {
  const { t } = useTranslation("catalog");
  const [draft, setDraft] = useState(config);

  return (
    <Dialog isOpen={open} onClose={onCancel} title={t("uds.configTitle")}>
      <DialogBody className="space-y-4">
        <FormField label={t("uds.defaultByteOrder")}>
          <Select
            size="lg"
            value={draft.defaultByteOrder ?? ""}
            onChange={(e) => setDraft({ ...draft, defaultByteOrder: (e.target.value || null) as UdsConfigFields["defaultByteOrder"] })}
          >
            <option value="">{t("uds.unset")}</option>
            <option value="big">{t("uds.byteOrders.big")}</option>
            <option value="little">{t("uds.byteOrders.little")}</option>
          </Select>
        </FormField>
        <FormField label={t("uds.dtcFormat")}>
          <Select
            size="lg"
            value={draft.dtcFormat ?? ""}
            onChange={(e) => setDraft({ ...draft, dtcFormat: (e.target.value || null) as UdsConfigFields["dtcFormat"] })}
          >
            <option value="">{t("uds.unset")}</option>
            <option value="iso14229">{t("uds.dtcFormats.iso14229")}</option>
            <option value="j2012">{t("uds.dtcFormats.j2012")}</option>
          </Select>
        </FormField>
      </DialogBody>
      <DialogFooter>
        <SecondaryButton onClick={onCancel}>{t("common:actions.cancel")}</SecondaryButton>
        <PrimaryButton onClick={() => onSave(draft)}>{t("editor.saveChanges")}</PrimaryButton>
      </DialogFooter>
    </Dialog>
  );
}
