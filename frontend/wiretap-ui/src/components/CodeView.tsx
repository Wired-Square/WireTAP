// ui/src/components/CodeView.tsx

import { forwardRef, useRef, useEffect, useCallback, useState } from "react";

export type CodeViewProps = {
  content: string;
  onChange: (next: string) => void;
  placeholder?: string;
  isDisabled?: boolean;
  readOnly?: boolean;
};

const CodeView = forwardRef<HTMLTextAreaElement, CodeViewProps>(
  ({ content, onChange, placeholder, isDisabled, readOnly }, ref) => {
    const lineNumbersRef = useRef<HTMLDivElement>(null);
    const [lineCount, setLineCount] = useState(1);

    // Update line count when content changes
    useEffect(() => {
      const lines = content.split("\n").length;
      setLineCount(Math.max(1, lines));
    }, [content]);

    // Sync scroll between textarea and line numbers
    const handleScroll = useCallback((e: React.UIEvent<HTMLTextAreaElement>) => {
      if (lineNumbersRef.current) {
        lineNumbersRef.current.scrollTop = e.currentTarget.scrollTop;
      }
    }, []);

    // Generate line numbers
    const lineNumbers = Array.from({ length: lineCount }, (_, i) => i + 1);

    return (
      <div className="flex-1 flex min-h-0 overflow-hidden">
        {/* Line numbers gutter */}
        <div
          ref={lineNumbersRef}
          className="flex-shrink-0 py-4 pr-3 pl-4 font-mono text-sm text-right text-muted bg-surface border-r border-default select-none overflow-hidden"
          style={{ minWidth: `${Math.max(3, String(lineCount).length + 1)}ch` }}
          aria-hidden="true"
        >
          {lineNumbers.map((num) => (
            <div key={num} className="leading-6">
              {num}
            </div>
          ))}
        </div>

        {/* Textarea */}
        <textarea
          ref={ref}
          value={content}
          onChange={(e) => onChange(e.target.value)}
          onScroll={handleScroll}
          disabled={isDisabled}
          readOnly={readOnly}
          className="flex-1 p-4 font-mono text-sm leading-6 bg-primary text-primary resize-none focus:outline-none disabled:opacity-60 disabled:cursor-not-allowed"
          placeholder={placeholder || ""}
          spellCheck={false}
        />
      </div>
    );
  }
);

CodeView.displayName = "CodeView";

export default CodeView;
