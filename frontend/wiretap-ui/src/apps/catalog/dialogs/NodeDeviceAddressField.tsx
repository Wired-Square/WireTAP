// ui/src/apps/catalog/dialogs/NodeDeviceAddressField.tsx
// Shared device-address input for the add/edit node dialogs (Modbus slaves).

import { useTranslation } from "react-i18next";
import { Alert } from "../../../components/Alert";
import { Button } from "../../../components/Button";
import { Input, FormField } from "../../../components/forms";
import { caption } from "../../../styles";

export type NodeDeviceAddressFieldProps = {
  /** Only Modbus catalogues attribute a device address to a node. */
  show?: boolean;
  value?: number;
  /** What the file gives in place of an address, kept until `onChange`. */
  unreadable?: string;
  onChange?: (v: number | undefined) => void;
};

export default function NodeDeviceAddressField({ show, value, unreadable, onChange }: NodeDeviceAddressFieldProps) {
  const { t } = useTranslation("catalog");
  if (!show) return null;
  return (
    <FormField label={t("modbusConfig.deviceAddress")} variant="default">
      {unreadable !== undefined && (
        <Alert
          tone="warning"
          size="sm"
          className="mb-2"
          action={
            <Button size="sm" onClick={() => onChange?.(undefined)}>
              {t("nodeDialog.removeAddress")}
            </Button>
          }
        >
          {t("nodeDialog.unreadableAddress", { value: unreadable })}
        </Alert>
      )}
      <Input
        size="lg"
        type="number"
        min={1}
        max={247}
        value={value ?? ""}
        onChange={(e) => {
          const n = parseInt(e.target.value, 10);
          onChange?.(Number.isNaN(n) ? undefined : n);
        }}
        placeholder="1"
      />
      <p className={`mt-2 ${caption}`}>{t("nodeDialog.deviceAddressHint")}</p>
    </FormField>
  );
}
