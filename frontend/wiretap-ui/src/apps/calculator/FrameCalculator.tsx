// ui/src/apps/calculator/FrameCalculator.tsx

import { useMemo, useState, useEffect, useCallback, useRef, useLayoutEffect } from "react";
import { RotateCcw, Copy, ClipboardPaste, History, Trash2, ArrowRight, Hash, Type, Binary, CopyPlus, Divide } from "../../components/icons";
import { useTranslation } from "react-i18next";
import { useCalculatorStore } from "../../stores/calculatorStore";
import AppLayout from "../../components/AppLayout";
import ByteBits from "../../components/ByteBits";
import Dialog, { DialogBody, DialogFooter } from "../../components/Dialog";
import FlexSeparator from "../../components/FlexSeparator";
import { SecondaryButton, PrimaryButton, Input } from "../../components/forms";
import { useSettings } from "../../hooks/useSettings";
import { readClipboardText, writeClipboardText } from "../../api/clipboard";
import { cleanHex, hexToBytes, numberToHex } from "../../utils/numberUtils";
import { decodeGroups, type GroupedValue, type GroupOrder, type Grouping } from "../../api/decode";
import { useAsyncAnswer } from "../../hooks/useAsyncAnswer";
import { caption, captionMuted, borderDivider, bgSurface } from "../../styles";
import { borderDefault, bgDataView } from "../../styles/colourTokens";
import { iconMd, iconSm, iconXs, iconLg, flexRowGap2 } from "../../styles/spacing";
import { sectionHeaderText } from "../../styles/typography";
import { Button, IconButton } from "../../components/Button";
import { Card } from "../../components/Card";
import { AppIcon } from "../../components/AppIcon";
const BYTE_ORDER_LABEL_KEYS: Record<GroupOrder, string> = {
  little: "byteOrder.little",
  big: "byteOrder.big",
  "mid-little": "byteOrder.midLittle",
  "mid-big": "byteOrder.midBig",
};

type GroupModeChoice = "1B" | "2B" | "4B" | "8B" | "custom-bits" | "custom-bytes";
export type CustomUnit = "bits" | "bytes";
export type InputMode = "hex" | "number" | "string";

function grouping(mode: GroupModeChoice, sizes: string): Grouping {
  if (mode === "custom-bits") return { text: sizes, unitBits: 1 };
  if (mode === "custom-bytes") return { text: sizes, unitBits: 8 };
  return mode;
}

function stringToHex(str: string): string {
  return Array.from(str)
    .map(c => c.charCodeAt(0).toString(16).padStart(2, '0'))
    .join('');
}

// Wrapper component that scales ByteBits to fit container width
type ScalingByteBitsProps = React.ComponentProps<typeof ByteBits>;

function ScalingByteBits(props: ScalingByteBitsProps) {
  const containerRef = useRef<HTMLDivElement>(null);
  const contentRef = useRef<HTMLDivElement>(null);
  const [scale, setScale] = useState(1);
  // Store the natural (unscaled) width of the content
  const naturalWidthRef = useRef<number>(0);

  useLayoutEffect(() => {
    const measureAndScale = () => {
      if (!containerRef.current || !contentRef.current) return;

      // Temporarily remove transform to measure natural width
      contentRef.current.style.transform = 'none';
      const naturalWidth = contentRef.current.scrollWidth;
      naturalWidthRef.current = naturalWidth;

      const containerWidth = containerRef.current.offsetWidth;

      if (naturalWidth > containerWidth && naturalWidth > 0) {
        // Scale down to fit, with a minimum scale of 0.4
        const newScale = Math.max(0.4, containerWidth / naturalWidth);
        contentRef.current.style.transform = `scale(${newScale})`;
        setScale(newScale);
      } else {
        // Content fits, use full scale
        contentRef.current.style.transform = 'scale(1)';
        setScale(1);
      }
    };

    // Measure after a frame to ensure layout is complete
    requestAnimationFrame(measureAndScale);

    // Also update on resize
    const observer = new ResizeObserver(() => {
      requestAnimationFrame(measureAndScale);
    });
    if (containerRef.current) {
      observer.observe(containerRef.current);
    }

    return () => observer.disconnect();
  }, [props.hexValue, props.totalBits]);

  return (
    <div ref={containerRef} className="w-full overflow-hidden">
      <div
        ref={contentRef}
        style={{
          transform: `scale(${scale})`,
          transformOrigin: 'top left',
        }}
      >
        <ByteBits {...props} />
      </div>
    </div>
  );
}

export default function FrameCalculator() {
  const { t } = useTranslation("calculator");
  const { settings } = useSettings();
  const [endianness, setEndianness] = useState<GroupOrder>("little");
  const [rotateInterval, setRotateInterval] = useState<number>(1);
  const [groupMode, setGroupMode] = useState<GroupModeChoice>("2B");
  const [customSizeInput, setCustomSizeInput] = useState<string>("1");
  const [inputMode, setInputMode] = useState<InputMode>("hex");
  const [rawInput, setRawInput] = useState<string>("");
  const [isRotating, setIsRotating] = useState<boolean>(false);

  // Memory/history state
  const [history, setHistory] = useState<string[]>([]);

  // Custom grouping dialog state
  const [showCustomDialog, setShowCustomDialog] = useState(false);
  const [dialogUnit, setDialogUnit] = useState<CustomUnit>("bytes");
  const [dialogInput, setDialogInput] = useState("");
  const [customLabel, setCustomLabel] = useState<string | null>(null);

  // History picker dialog state
  const [showHistoryDialog, setShowHistoryDialog] = useState(false);

  // Endianness dialog state
  const [showEndiannessDialog, setShowEndiannessDialog] = useState(false);

  // Rotate interval dialog state
  const [showRotateDialog, setShowRotateDialog] = useState(false);

  // Scale calculator dialog state
  const [showScaleDialog, setShowScaleDialog] = useState(false);
  const [targetValueInput, setTargetValueInput] = useState("");

  // Get binary colour from settings, default to teal
  const binaryColour = settings?.binary_one_colour || "#14b8a6";

  // Convert rawInput to hexInput based on inputMode
  const hexInput = useMemo(() => {
    if (inputMode === "hex") {
      return rawInput;
    } else if (inputMode === "number") {
      try {
        const num = rawInput.trim();
        if (!num) return "";
        // Support both decimal and hex (0x prefix) input
        const value = num.startsWith("0x") || num.startsWith("0X")
          ? BigInt(num)
          : BigInt(num);
        const beHex = numberToHex(value);
        // Apply byte ordering based on endianness
        // numberToHex produces big-endian, so reverse bytes for little-endian
        if (endianness === "little") {
          const beBytes = hexToBytes(beHex);
          return beBytes.reverse().map(b => b.toString(16).padStart(2, '0')).join('');
        } else if (endianness === "mid-little" || endianness === "mid-big") {
          // Mid-endian: swap bytes within each 16-bit word
          const beBytes = hexToBytes(beHex);
          // Pad to even number of bytes for word swapping
          if (beBytes.length % 2 !== 0) beBytes.unshift(0);
          const result: number[] = [];
          for (let i = 0; i < beBytes.length; i += 2) {
            if (endianness === "mid-little") {
              // Swap bytes within words, then reverse word order
              result.unshift(beBytes[i + 1], beBytes[i]);
            } else {
              // Just swap bytes within each word
              result.push(beBytes[i + 1], beBytes[i]);
            }
          }
          return result.map(b => b.toString(16).padStart(2, '0')).join('');
        }
        return beHex;
      } catch {
        return "";
      }
    } else if (inputMode === "string") {
      return stringToHex(rawInput);
    }
    return "";
  }, [rawInput, inputMode, endianness]);

  const bytes = useMemo(() => hexToBytes(cleanHex(hexInput)), [hexInput]);

  const groups = useAsyncAnswer<GroupedValue[]>(
    () => decodeGroups(bytes, grouping(groupMode, customSizeInput), endianness),
    [bytes, groupMode, customSizeInput, endianness],
    [],
  );

  // Handler for bit toggles - updates the original hex input
  const handleBitToggle = useCallback((groupIndex: number, newHexValue: string) => {
    const group = groups[groupIndex];
    if (!group) return;

    // Get the current bytes array
    const currentBytes = [...bytes];

    // Parse the new hex value
    const newBytes = hexToBytes(cleanHex(newHexValue));

    // Update the original bytes at the correct position
    // startByteIndex tells us where this group's bytes are in the original data
    const startIdx = group.startByteIndex;
    for (let i = 0; i < newBytes.length && startIdx + i < currentBytes.length; i++) {
      currentBytes[startIdx + i] = newBytes[i];
    }

    // Convert back to hex and update the input
    const newHexInput = currentBytes.map(b => b.toString(16).padStart(2, '0')).join('');
    setRawInput(newHexInput);
  }, [groups, bytes]);

  // Check for pending hex data from other panels
  const pendingHexData = useCalculatorStore((s) => s.pendingHexData);
  const clearPendingHexData = useCalculatorStore((s) => s.clearPendingHexData);

  useEffect(() => {
    if (pendingHexData) {
      // Add current value to history before replacing (if not empty and not duplicate)
      const currentValue = rawInput.trim();
      if (currentValue && !history.includes(currentValue)) {
        setHistory((prev) => [...prev, currentValue]);
      }
      setInputMode("hex");
      setRawInput(pendingHexData);
      clearPendingHexData();
    }
  }, [pendingHexData, clearPendingHexData, rawInput, history]);

  // M+ button handler - adds current value to history if not already present
  const handleMemoryAdd = useCallback(() => {
    const value = rawInput.trim();
    if (!value) return;
    // Don't add if already in history
    if (history.includes(value)) return;
    setHistory((prev) => [...prev, value]);
  }, [rawInput, history]);

  const handleCopy = async () => {
    try {
      await writeClipboardText(cleanHex(hexInput));
    } catch (err) {
      console.warn("Copy failed", err);
    }
  };

  const handlePaste = async () => {
    try {
      const text = await readClipboardText();
      if (text) setRawInput((prev: string) => (prev || "").concat(text));
    } catch (err) {
      console.warn("Paste failed", err);
    }
  };

  const handleCopyValue = useCallback(async (value: string) => {
    try {
      await writeClipboardText(value);
    } catch (err) {
      console.warn("Copy failed", err);
    }
  }, []);

  // Rotation logic
  const rotateEndianness = useCallback(() => {
    const endiannessOrder: GroupOrder[] = ["little", "big", "mid-little", "mid-big"];
    const currentIndex = endiannessOrder.indexOf(endianness);
    const nextIndex = (currentIndex + 1) % endiannessOrder.length;
    setEndianness(endiannessOrder[nextIndex]);
  }, [endianness]);

  const toggleRotate = useCallback(() => {
    setIsRotating((prev) => !prev);
  }, []);

  // Grouping dialog handlers
  const openGroupingDialog = useCallback(() => {
    // Pre-populate with current custom values if in custom mode
    if (groupMode === "custom-bits" || groupMode === "custom-bytes") {
      setDialogUnit(groupMode === "custom-bits" ? "bits" : "bytes");
      setDialogInput(customSizeInput);
    } else {
      setDialogUnit("bytes");
      setDialogInput("");
    }
    setShowCustomDialog(true);
  }, [groupMode, customSizeInput]);

  const handlePresetSelect = useCallback((mode: GroupModeChoice) => {
    setGroupMode(mode);
    setCustomLabel(null);
    setShowCustomDialog(false);
  }, []);

  const handleCustomOk = useCallback(() => {
    const trimmed = dialogInput.trim();
    if (trimmed) {
      const newMode: GroupModeChoice = dialogUnit === "bits" ? "custom-bits" : "custom-bytes";
      setGroupMode(newMode);
      setCustomSizeInput(trimmed);
      // Create a display label
      const unitLabel = dialogUnit === "bits" ? "b" : "B";
      setCustomLabel(`${trimmed}${unitLabel}`);
    }
    setShowCustomDialog(false);
  }, [dialogInput, dialogUnit]);

  const handleCustomCancel = useCallback(() => {
    setShowCustomDialog(false);
  }, []);

  // History picker dialog handlers
  const openHistoryDialog = useCallback(() => {
    if (history.length > 0) {
      setShowHistoryDialog(true);
    }
  }, [history.length]);

  const handleHistoryCopyToClipboard = useCallback(async (value: string) => {
    try {
      await writeClipboardText(value);
    } catch (err) {
      console.warn("Copy failed", err);
    }
  }, []);

  const handleHistorySetActive = useCallback((value: string) => {
    setRawInput(value);
    setShowHistoryDialog(false);
  }, []);

  const handleHistoryDelete = useCallback((index: number) => {
    setHistory((prev) => prev.filter((_, i) => i !== index));
  }, []);

  const handleHistoryDialogClose = useCallback(() => {
    setShowHistoryDialog(false);
  }, []);

  const handleHistoryCopyAll = useCallback(async () => {
    try {
      await writeClipboardText(history.join('\n'));
    } catch (err) {
      console.warn("Copy failed", err);
    }
  }, [history]);

  // Auto-rotate effect
  useEffect(() => {
    if (!isRotating || rotateInterval <= 0) return;

    const intervalMs = rotateInterval * 1000;
    const timer = setInterval(() => {
      rotateEndianness();
    }, intervalMs);

    return () => clearInterval(timer);
  }, [isRotating, rotateInterval, rotateEndianness]);

  const topBar = (
    <div className={`${bgSurface} ${borderDivider} px-4 py-2 space-y-2`}>
      {/* First row: All buttons */}
      <div className="flex flex-wrap items-center gap-2">
        <AppIcon app="frame-calculator" className={iconLg} />

        <FlexSeparator />

        {/* Rotate button */}
        <IconButton
          variant="surface"
          tone="warning"
          pressed={isRotating}
          title={isRotating ? t("tooltips.stopRotation") : t("tooltips.startRotation")}
          onClick={toggleRotate}
        >
          <RotateCcw className={`${iconMd} ${isRotating ? "animate-spin" : ""}`} />
        </IconButton>

        {/* Rotate interval button - opens dialog */}
        <Button
          onClick={() => setShowRotateDialog(true)}
          title={t("tooltips.rotationInterval")}
        >
          {rotateInterval}s
        </Button>

        {/* Endianness button - opens dialog */}
        <Button
          onClick={() => setShowEndiannessDialog(true)}
          title={t("tooltips.byteOrder")}
        >
          {t(BYTE_ORDER_LABEL_KEYS[endianness])}
        </Button>

        {/* Separator */}
        <FlexSeparator />

        {/* Grouping button - opens dialog with all options */}
        <Button
          onClick={openGroupingDialog}
          title={t("tooltips.groupingMode")}
        >
          {(groupMode === "custom-bits" || groupMode === "custom-bytes") && customLabel
            ? customLabel
            : groupMode}
        </Button>

        {/* Separator */}
        <FlexSeparator />

        {/* Input mode selector - icon buttons */}
        <Button
          onClick={() => setInputMode("hex")}
          pressed={inputMode === "hex"}
          title={t("tooltips.hexInput")}
        >
          <Binary className={iconMd} />
        </Button>
        <Button
          onClick={() => setInputMode("number")}
          pressed={inputMode === "number"}
          title={t("tooltips.numberInput")}
        >
          <Hash className={iconMd} />
        </Button>
        <Button
          onClick={() => setInputMode("string")}
          pressed={inputMode === "string"}
          title={t("tooltips.stringInput")}
        >
          <Type className={iconMd} />
        </Button>

        {/* Separator */}
        <FlexSeparator />

        {/* Memory buttons */}
        <Button
          onClick={handleMemoryAdd}
          disabled={!rawInput.trim() || history.includes(rawInput.trim())}
          title={t("tooltips.addToMemory")}
        >
          M+
        </Button>
        <Button
          onClick={openHistoryDialog}
          tone={history.length > 0 ? "primary" : "neutral"}
          title={history.length > 0 ? t("tooltips.memoryCount", { count: history.length }) : t("tooltips.memoryEmpty")}
        >
          M{history.length > 0 && <span className="ml-1 text-xs opacity-70">{history.length}</span>}
        </Button>

        {/* Separator */}
        <FlexSeparator />

        {/* Clipboard buttons */}
        <IconButton
          onClick={handleCopy}
          variant="surface"
          title={t("tooltips.copyHex")}
        >
          <Copy className={iconMd} />
        </IconButton>
        <IconButton
          onClick={handlePaste}
          variant="surface"
          title={t("tooltips.paste")}
        >
          <ClipboardPaste className={iconMd} />
        </IconButton>

        {/* Separator */}
        <FlexSeparator />

        {/* Scale calculator button */}
        <IconButton
          onClick={() => {
            setTargetValueInput("");
            setShowScaleDialog(true);
          }}
          variant="surface"
          title={t("tooltips.calculateScale")}
          disabled={groups.length === 0}
        >
          <Divide className={iconMd} />
        </IconButton>
      </div>

      {/* Second row: Input only */}
      <div className={flexRowGap2}>
        <Input
          type="text"
          value={rawInput}
          onChange={(e) => setRawInput(e.target.value)}
          size="lg"
          className="flex-1 min-w-32 font-ubuntu-mono text-base tracking-wider"
          placeholder={
            inputMode === "hex"
              ? "01020304"
              : inputMode === "number"
              ? "16909060"
              : t("labels.stringPlaceholder")
          }
        />
        {inputMode !== "hex" && hexInput && (
          <span className={`${caption} font-mono shrink-0`}>
            → {hexInput}
          </span>
        )}
      </div>
    </div>
  );

  return (
    <>
      <AppLayout topBar={topBar}>
        {/* Bubble container */}
        <div className={`flex-1 flex flex-col min-h-0 rounded-lg border ${borderDefault} overflow-hidden ${bgDataView}`}>
          <div className="flex-1 overflow-y-auto p-6 space-y-4">
          <div className="grid grid-cols-1 gap-4">
            {groups.map((g, groupIdx) => {
              // Format hex with uppercase pairs and no 0x prefix
              const hexFormatted = g.hex
                .replace('0x', '')
                .toUpperCase()
                .match(/.{1,2}/g)
                ?.join(' ') || '';

              return (
                <Card key={g.index} padding="lg" className="flex flex-col gap-3">
                  {/* Top section: Values */}
                  <div className="min-w-0">
                    {/* Header */}
                    <div className="mb-3">
                      <div className="text-sm font-semibold text-primary">
                        {t("labels.group", { index: g.index })}
                      </div>
                      <div className={captionMuted}>
                        {t("labels.bitCount", { count: g.bits })}
                      </div>
                    </div>

                    {/* Values with copy buttons */}
                    <div className="space-y-1 text-sm">
                      <div className="flex justify-between items-center group">
                        <span>{t("labels.hex")}</span>
                        <div className={flexRowGap2}>
                          <span className="font-mono">{hexFormatted}</span>
                          <IconButton
                            onClick={() => handleCopyValue(g.hex.replace('0x', ''))}
                            size="sm"
                            className="opacity-0 group-hover:opacity-100 transition-opacity"
                            title={t("tooltips.copyHexValue")}
                          >
                            <Copy className={`${iconXs} text-secondary`} />
                          </IconButton>
                        </div>
                      </div>
                      <div className="flex justify-between items-center group">
                        <span>{t("labels.unsigned")}</span>
                        <div className={flexRowGap2}>
                          <span className="font-mono">{g.unsigned}</span>
                          <IconButton
                            onClick={() => handleCopyValue(g.unsigned)}
                            size="sm"
                            className="opacity-0 group-hover:opacity-100 transition-opacity"
                            title={t("tooltips.copyUnsigned")}
                          >
                            <Copy className={`${iconXs} text-secondary`} />
                          </IconButton>
                        </div>
                      </div>
                      <div className="flex justify-between items-center group">
                        <span>{t("labels.signedTwos")}</span>
                        <div className={flexRowGap2}>
                          <span className="font-mono">{g.signedTwos}</span>
                          <IconButton
                            onClick={() => handleCopyValue(g.signedTwos)}
                            size="sm"
                            className="opacity-0 group-hover:opacity-100 transition-opacity"
                            title={t("tooltips.copySignedTwos")}
                          >
                            <Copy className={`${iconXs} text-secondary`} />
                          </IconButton>
                        </div>
                      </div>
                      <div className="flex justify-between items-center group">
                        <span>{t("labels.signedOnes")}</span>
                        <div className={flexRowGap2}>
                          <span className="font-mono">{g.signedOnes}</span>
                          <IconButton
                            onClick={() => handleCopyValue(g.signedOnes)}
                            size="sm"
                            className="opacity-0 group-hover:opacity-100 transition-opacity"
                            title={t("tooltips.copySignedOnes")}
                          >
                            <Copy className={`${iconXs} text-secondary`} />
                          </IconButton>
                        </div>
                      </div>
                      <div className="flex justify-between items-center group">
                        <span>{t("labels.signMagnitude")}</span>
                        <div className={flexRowGap2}>
                          <span className="font-mono">{g.signedMag}</span>
                          <IconButton
                            onClick={() => handleCopyValue(g.signedMag)}
                            size="sm"
                            className="opacity-0 group-hover:opacity-100 transition-opacity"
                            title={t("tooltips.copySignMag")}
                          >
                            <Copy className={`${iconXs} text-secondary`} />
                          </IconButton>
                        </div>
                      </div>
                      <div className="flex justify-between items-center group">
                        <span>{t("labels.text")}</span>
                        <div className={flexRowGap2}>
                          <span className="font-mono break-all">{g.text}</span>
                          <IconButton
                            onClick={() => handleCopyValue(g.text)}
                            size="sm"
                            className="opacity-0 group-hover:opacity-100 transition-opacity"
                            title={t("tooltips.copyText")}
                          >
                            <Copy className={`${iconXs} text-secondary`} />
                          </IconButton>
                        </div>
                      </div>
                    </div>
                  </div>

                  {/* Bottom section: Bit preview - always below values */}
                  <div className="flex-shrink-0 pt-2 border-t border-default overflow-hidden">
                    <div className="flex justify-between items-center group mb-2">
                      <span className="text-sm">{t("labels.binary")}</span>
                      <IconButton
                        onClick={() => handleCopyValue(g.binary)}
                        size="sm"
                        className="opacity-0 group-hover:opacity-100 transition-opacity"
                        title={t("tooltips.copyBinary")}
                      >
                        <Copy className={`${iconXs} text-secondary`} />
                      </IconButton>
                    </div>
                    <ScalingByteBits
                      hexValue={g.displayHex}
                      byteOrder="big"
                      bitColor={binaryColour}
                      totalBits={g.bits}
                      bitOffset={g.bitOffset}
                      startByteIndex={g.startByteIndex}
                      usedBitStart={g.usedBitStart}
                      usedBitEnd={g.usedBitEnd}
                      interactive={true}
                      onBitToggle={(newHex) => handleBitToggle(groupIdx, newHex)}
                    />
                  </div>
                </Card>
              );
            })}
          </div>
          </div>
        </div>
      </AppLayout>

      {/* Grouping Dialog */}
      <Dialog
        isOpen={showCustomDialog}
        size="sm"
        onClose={handleCustomCancel}
        title={t("dialogs.groupingMode.title")}
      >
        <DialogBody className="space-y-4">
          {/* Preset options */}
          <div>
            <label className={`block ${sectionHeaderText} mb-2`}>
              {t("dialogs.groupingMode.preset")}
            </label>
            <div className="grid grid-cols-4 gap-2">
              {(["1B", "2B", "4B", "8B"] as GroupModeChoice[]).map((mode) => (
                <Button
                  key={mode}
                  onClick={() => handlePresetSelect(mode)}
                  variant="outline"
                  tone="primary"
                  pressed={groupMode === mode}
                >
                  {mode}
                </Button>
              ))}
            </div>
          </div>

          {/* Divider */}
          <div className="flex items-center gap-3">
            <div className="flex-1 h-px bg-hover" />
            <span className={captionMuted}>{t("dialogs.groupingMode.orCustom")}</span>
            <div className="flex-1 h-px bg-hover" />
          </div>

          {/* Custom unit selector */}
          <div>
            <label className={`block ${sectionHeaderText} mb-2`}>
              {t("dialogs.groupingMode.unit")}
            </label>
            <div className="flex gap-2">
              <Button
                onClick={() => setDialogUnit("bits")}
                variant="outline"
                tone="primary"
                pressed={dialogUnit === "bits"}
                className="flex-1"
              >
                {t("dialogs.groupingMode.bits")}
              </Button>
              <Button
                onClick={() => setDialogUnit("bytes")}
                variant="outline"
                tone="primary"
                pressed={dialogUnit === "bytes"}
                className="flex-1"
              >
                {t("dialogs.groupingMode.bytes")}
              </Button>
            </div>
          </div>

          {/* Custom sizes input */}
          <div>
            <label className={`block ${sectionHeaderText} mb-2`}>
              {t("dialogs.groupingMode.groupSizes")}
            </label>
            <Input
              type="text"
              value={dialogInput}
              onChange={(e) => setDialogInput(e.target.value)}
              size="lg"
              mono
              placeholder={dialogUnit === "bits" ? t("dialogs.groupingMode.customPlaceholderBits") : t("dialogs.groupingMode.customPlaceholderBytes")}
            />
            <p className={`${caption} mt-1`}>
              {dialogUnit === "bits" ? t("dialogs.groupingMode.bitSizesHint") : t("dialogs.groupingMode.byteSizesHint")}
            </p>
          </div>
        </DialogBody>
        <DialogFooter>
          <SecondaryButton onClick={handleCustomCancel}>{t("common:actions.close")}</SecondaryButton>
          <PrimaryButton
            onClick={handleCustomOk}
            disabled={!dialogInput.trim()}
          >
            {t("dialogs.groupingMode.applyCustom")}
          </PrimaryButton>
        </DialogFooter>
      </Dialog>

      {/* History Picker Dialog */}
      <Dialog
        isOpen={showHistoryDialog}
        onClose={handleHistoryDialogClose}
        title={t("dialogs.memory.title")}
        icon={<History className="text-accent-primary" />}
      >
        <DialogBody>
          <div className="space-y-2 max-h-80 overflow-y-auto">
            {history.map((item, index) => {
              const isCurrentItem = item === rawInput.trim();
              return (
                <div
                  key={index}
                  className={`flex items-center gap-2 p-3 rounded-lg border transition-colors ${
                    isCurrentItem
                      ? "border-accent-primary bg-info"
                      : "border-default hover:bg-hover"
                  }`}
                >
                  <span className="text-xs text-muted w-6">
                    {index + 1}
                  </span>
                  <span className="flex-1 font-led text-sm text-accent-primary uppercase tracking-wider truncate">
                    {item}
                  </span>
                  <div className="flex items-center gap-1">
                    <IconButton
                      onClick={() => handleHistoryCopyToClipboard(item)}
                      variant="surface"
                      title={t("tooltips.copyToClipboard")}
                    >
                      <Copy className={iconSm} />
                    </IconButton>
                    <IconButton
                      onClick={() => handleHistorySetActive(item)}
                      variant="surface"
                      tone="primary"
                      title={t("tooltips.setActive")}
                    >
                      <ArrowRight className={iconSm} />
                    </IconButton>
                    <IconButton
                      onClick={() => handleHistoryDelete(index)}
                      variant="surface"
                      tone="danger"
                      title={t("tooltips.deleteFromMemory")}
                    >
                      <Trash2 className={iconSm} />
                    </IconButton>
                  </div>
                </div>
              );
            })}
          </div>
        </DialogBody>
        <DialogFooter className="justify-between">
          <Button
            onClick={handleHistoryCopyAll}
            variant="tonal"
            tone="primary"
            size="lg"
            title={t("tooltips.copyAllHistory")}
          >
            <CopyPlus className={iconMd} />
            {t("dialogs.memory.copyAll")}
          </Button>
          <SecondaryButton onClick={handleHistoryDialogClose}>{t("common:actions.close")}</SecondaryButton>
        </DialogFooter>
      </Dialog>

      {/* Endianness Dialog */}
      <Dialog
        isOpen={showEndiannessDialog}
        size="sm"
        onClose={() => setShowEndiannessDialog(false)}
        title={t("dialogs.byteOrder.title")}
      >
        <DialogBody>
          <div className="grid grid-cols-2 gap-2">
            {(Object.keys(BYTE_ORDER_LABEL_KEYS) as GroupOrder[]).map((order) => (
              <Button
                key={order}
                onClick={() => {
                  setEndianness(order);
                  setShowEndiannessDialog(false);
                }}
                variant="outline"
                tone="primary"
                pressed={endianness === order}
              >
                {t(BYTE_ORDER_LABEL_KEYS[order])}
              </Button>
            ))}
          </div>
        </DialogBody>
        <DialogFooter>
          <SecondaryButton onClick={() => setShowEndiannessDialog(false)}>{t("common:actions.close")}</SecondaryButton>
        </DialogFooter>
      </Dialog>

      {/* Rotate Interval Dialog */}
      <Dialog
        isOpen={showRotateDialog}
        size="sm"
        onClose={() => setShowRotateDialog(false)}
        title={t("dialogs.rotationInterval.title")}
      >
        <DialogBody>
          <div className="grid grid-cols-3 gap-2">
            {[1, 2, 3, 5, 10, 15].map((interval) => (
              <Button
                key={interval}
                onClick={() => {
                  setRotateInterval(interval);
                  setShowRotateDialog(false);
                }}
                variant="outline"
                tone="primary"
                pressed={rotateInterval === interval}
              >
                {interval}s
              </Button>
            ))}
          </div>
        </DialogBody>
        <DialogFooter>
          <SecondaryButton onClick={() => setShowRotateDialog(false)}>{t("common:actions.close")}</SecondaryButton>
        </DialogFooter>
      </Dialog>

      {/* Scale Calculator Dialog */}
      <Dialog
        isOpen={showScaleDialog}
        size="sm"
        onClose={() => setShowScaleDialog(false)}
        title={t("dialogs.scale.title")}
        icon={<Divide className="text-accent-primary" />}
      >
        <DialogBody className="space-y-4">
          {/* Raw value display */}
          <div>
            <label className={`block ${sectionHeaderText} mb-1`}>
              {t("dialogs.scale.rawValue")}
            </label>
            <div className="px-3 py-2 rounded border bg-surface border-default font-mono text-sm">
              {groups.length > 0 ? groups[0].unsigned : "—"}
            </div>
          </div>

          {/* Target value input */}
          <div>
            <label className={`block ${sectionHeaderText} mb-1`}>
              {t("dialogs.scale.targetValue")}
            </label>
            <Input
              type="text"
              value={targetValueInput}
              onChange={(e) => setTargetValueInput(e.target.value)}
              size="lg"
              mono
              placeholder={t("dialogs.scale.valuePlaceholder")}
              autoFocus
            />
          </div>

          {/* Calculated scale */}
          {(() => {
            if (groups.length === 0) return null;
            const rawValue = groups[0].unsigned;
            const targetValue = (() => {
              try {
                const trimmed = targetValueInput.trim();
                if (!trimmed) return null;
                return parseFloat(trimmed);
              } catch {
                return null;
              }
            })();

            if (targetValue === null || isNaN(targetValue) || Number(rawValue) === 0) return null;

            const scale = targetValue / Number(rawValue);

            return (
              <Card tone="info" padding="lg">
                <div className="text-sm text-secondary mb-1">
                  {t("dialogs.scale.scaleFactor")}
                </div>
                <div className={flexRowGap2}>
                  <span className="text-2xl font-mono font-semibold text-accent-primary">
                    {scale.toPrecision(6)}
                  </span>
                  <IconButton
                    onClick={() => handleCopyValue(scale.toPrecision(6))}
                    size="sm"
                    title={t("tooltips.copyScaleFactor")}
                  >
                    <Copy className={`${iconMd} text-accent-primary`} />
                  </IconButton>
                </div>
                <div className={`${caption} mt-2 font-mono`}>
                  {targetValue} ÷ {rawValue} = {scale.toPrecision(6)}
                </div>
                <div className={`${caption} mt-1`}>
                  {t("dialogs.scale.formula", { scale: scale.toPrecision(6) })}
                </div>
              </Card>
            );
          })()}
        </DialogBody>
        <DialogFooter>
          <SecondaryButton onClick={() => setShowScaleDialog(false)}>{t("common:actions.close")}</SecondaryButton>
        </DialogFooter>
      </Dialog>
    </>
  );
}
