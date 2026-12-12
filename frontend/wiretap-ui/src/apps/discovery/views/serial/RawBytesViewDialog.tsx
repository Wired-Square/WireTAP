// ui/src/apps/discovery/views/serial/RawBytesViewDialog.tsx
//
// Dialog for configuring raw bytes display mode (individual vs chunked).

import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { flexRowGap2 } from '../../../../styles/spacing';
import Dialog, { DialogBody, DialogFooter } from '../../../../components/Dialog';
import { Input, Select, SecondaryButton, PrimaryButton } from '../../../../components/forms';
import { labelSmall, helpText } from '../../../../styles';
import type { RawBytesViewConfig, RawBytesDisplayMode } from '../../../../stores/discoveryStore';
import { Button } from '../../../../components/Button';
import { getLineByteTimeUs } from '../../../../api/capture';
import { tlog } from '../../../../api/settings';

interface RawBytesViewDialogProps {
  isOpen: boolean;
  onClose: () => void;
  profileId: string | null;
  config: RawBytesViewConfig;
  onApply: (config: RawBytesViewConfig) => void;
}

/** Common baud rates for the dropdown */
const COMMON_BAUD_RATES = [300, 1200, 2400, 4800, 9600, 19200, 38400, 57600, 115200, 230400, 460800, 921600];

export default function RawBytesViewDialog({ isOpen, onClose, profileId, config, onApply }: RawBytesViewDialogProps) {
  const { t } = useTranslation("discovery");
  const [displayMode, setDisplayMode] = useState<RawBytesDisplayMode>(config.displayMode);
  const [chunkGapUs, setChunkGapUs] = useState(config.chunkGapUs);
  const [baudRate, setBaudRate] = useState(9600);
  const [idleMultiplier, setIdleMultiplier] = useState(2);
  const [byteTimeUs, setByteTimeUs] = useState<number | null>(null);

  useEffect(() => {
    if (isOpen) {
      setDisplayMode(config.displayMode);
      setChunkGapUs(config.chunkGapUs);
    }
  }, [isOpen, config]);

  useEffect(() => {
    if (!isOpen) return;
    let current = true;
    getLineByteTimeUs(profileId, baudRate).then(
      (us) => current && setByteTimeUs(us),
      (error) => tlog.info(`[RawBytesViewDialog] Failed to read the line's byte time: ${error}`),
    );
    return () => {
      current = false;
    };
  }, [isOpen, profileId, baudRate]);

  const suggestedGapUs = byteTimeUs === null ? null : byteTimeUs * idleMultiplier;

  return (
    <Dialog isOpen={isOpen} onClose={onClose} title={t("serial.rawBytesTitle")}>
      <DialogBody className="space-y-4">
        <div className="space-y-3">
          {/* Display Mode Selection */}
          <div className="space-y-2">
            <span className={labelSmall}>{t("serial.displayMode")}</span>

            <Button
              onClick={() => setDisplayMode('individual')}
              variant="outline"
              tone="primary"
              pressed={displayMode === 'individual'}
            >
              <div className="font-medium">{t("serial.individualBytes")}</div>
              <div className={`text-xs mt-0.5 ${displayMode === 'individual' ? 'text-accent-primary/70' : 'text-muted'}`}>
                {t("serial.individualDescription")}
              </div>
            </Button>

            <Button
              onClick={() => setDisplayMode('chunked')}
              variant="outline"
              tone="primary"
              pressed={displayMode === 'chunked'}
            >
              <div className="font-medium">{t("serial.chunkedBytes")}</div>
              <div className={`text-xs mt-0.5 ${displayMode === 'chunked' ? 'text-accent-primary/70' : 'text-muted'}`}>
                {t("serial.chunkedDescription")}
              </div>
            </Button>
          </div>

          {/* Chunk Gap Threshold - only shown when chunked mode selected */}
          {displayMode === 'chunked' && (
            <div className="ml-4 pl-4 border-l-2 border-accent-primary space-y-3 py-2">
              {/* Baud rate calculator */}
              <div className="bg-surface rounded-lg p-3 space-y-2">
                <span className={labelSmall}>{t("serial.calculateFromBaud")}</span>
                <div className={flexRowGap2}>
                  <Select
                    size="lg"
                    value={baudRate}
                    onChange={(e) => setBaudRate(Number(e.target.value))}
                    className="flex-1"
                  >
                    {COMMON_BAUD_RATES.map((rate) => (
                      <option key={rate} value={rate}>{t("serial.baudUnit", { rate: rate.toLocaleString() })}</option>
                    ))}
                  </Select>
                  <span className="text-muted text-sm">×</span>
                  <Select
                    size="lg"
                    value={idleMultiplier}
                    onChange={(e) => setIdleMultiplier(Number(e.target.value))}
                    className="w-20"
                  >
                    <option value={1.5}>1.5×</option>
                    <option value={2}>2×</option>
                    <option value={3}>3×</option>
                    <option value={3.5}>3.5×</option>
                    <option value={5}>5×</option>
                    <option value={10}>10×</option>
                    <option value={50}>50×</option>
                    <option value={100}>100×</option>
                  </Select>
                  <PrimaryButton onClick={() => suggestedGapUs !== null && setChunkGapUs(suggestedGapUs)} disabled={suggestedGapUs === null} size="sm">
                    {t("serial.applyBaud")}
                  </PrimaryButton>
                </div>
                {suggestedGapUs !== null && (
                  <div className={helpText}>
                    {t("serial.byteTimeHint", { us: byteTimeUs, threshold: suggestedGapUs.toLocaleString() })}
                  </div>
                )}
              </div>

              {/* Manual input */}
              <div className="space-y-1">
                <label className={labelSmall}>{t("serial.chunkGapLabel")}</label>
                <Input
                  size="lg"
                  type="number"
                  value={chunkGapUs}
                  onChange={(e) => setChunkGapUs(Math.max(1, Number(e.target.value)))}
                  min={1}
                  step={100}
                />
                <p className={helpText}>
                  {t("serial.chunkGapHint")}
                </p>
              </div>
            </div>
          )}
        </div>
      </DialogBody>
      <DialogFooter>
        <SecondaryButton onClick={onClose}>{t("modbusScan.cancel")}</SecondaryButton>
        <PrimaryButton
          onClick={() => {
            onApply({ displayMode, chunkGapUs });
            onClose();
          }}
        >
          {t("serial.apply")}
        </PrimaryButton>
      </DialogFooter>
    </Dialog>
  );
}
