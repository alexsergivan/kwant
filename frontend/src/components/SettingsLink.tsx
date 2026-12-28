import React from 'react';
import { ChevronRight } from 'lucide-react';

/** "Open Settings ›" after a line that sends the person there, or the way in words when nothing opens it from here. */
export const SettingsLink: React.FC<{ onOpenSettings?: () => void; className?: string }> = ({ onOpenSettings, className = '' }) =>
  onOpenSettings ? (
    <button type="button" onClick={onOpenSettings} className={`inline-flex items-center gap-0.5 font-medium text-sky-300 hover:text-sky-200 underline-offset-2 hover:underline ${className}`.trim()}>
      Open Settings <ChevronRight size={11} aria-hidden="true" />
    </button>
  ) : (
    <span>Check Settings › This space › Apps & accounts.</span>
  );
