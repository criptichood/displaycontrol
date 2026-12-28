export function DisplayIcon({ isBuiltin }: { isBuiltin: boolean }) {
  return (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.75">
      {isBuiltin ? (
        <>
          <rect x="3" y="4" width="18" height="12" rx="2" />
          <path d="M2 20h20" />
        </>
      ) : (
        <>
          <rect x="2" y="3" width="20" height="14" rx="2" />
          <path d="M8 21h8M12 17v4" />
        </>
      )}
    </svg>
  );
}

export function ProfileSchematic({ id }: { id: string }) {
  if (id === "desk-single") {
    return (
      <svg viewBox="0 0 180 80" fill="none">
        <rect x="20" y="28" width="52" height="34" rx="4" fill="rgba(255,255,255,0.04)" stroke="rgba(160,180,210,0.4)" strokeWidth="1.4" />
        <line x1="12" y1="66" x2="80" y2="66" stroke="rgba(160,180,210,0.4)" strokeWidth="2" />
        <rect x="86" y="16" width="76" height="46" rx="5" fill="rgba(0,196,255,0.22)" stroke="#00C4FF" strokeWidth="1.8" />
        <line x1="124" y1="62" x2="124" y2="70" stroke="#00C4FF" strokeWidth="2.2" />
        <line x1="108" y1="70" x2="140" y2="70" stroke="#00C4FF" strokeWidth="2" />
      </svg>
    );
  }
  if (id === "dual-studio") {
    return (
      <svg viewBox="0 0 180 80" fill="none">
        <rect x="16" y="26" width="58" height="36" rx="4" fill="rgba(0,230,118,0.16)" stroke="#00E676" strokeWidth="1.6" />
        <line x1="8" y1="66" x2="82" y2="66" stroke="#00E676" strokeWidth="2" />
        <rect x="88" y="16" width="76" height="46" rx="5" fill="rgba(0,212,255,0.18)" stroke="#00F0FF" strokeWidth="1.6" />
        <line x1="126" y1="62" x2="126" y2="70" stroke="#00F0FF" strokeWidth="2" />
        <path d="M56 38 L112 28" stroke="#FFFFFF" strokeWidth="1.4" strokeDasharray="3 3" />
        <circle cx="112" cy="28" r="3" fill="#00F0FF" />
      </svg>
    );
  }
  if (id === "portable") {
    return (
      <svg viewBox="0 0 180 80" fill="none">
        <rect x="20" y="24" width="60" height="38" rx="4" fill="rgba(255,167,38,0.16)" stroke="#FF9100" strokeWidth="1.7" />
        <line x1="12" y1="66" x2="88" y2="66" stroke="#FF9100" strokeWidth="2" />
        <rect x="96" y="18" width="68" height="42" rx="4" fill="rgba(255,255,255,0.03)" stroke="rgba(160,180,210,0.32)" strokeDasharray="3 3" strokeWidth="1.2" />
      </svg>
    );
  }
  return (
    <svg viewBox="0 0 180 80" fill="none">
      <rect x="22" y="24" width="66" height="40" rx="4" fill="rgba(156,123,255,0.18)" stroke="#9C7BFF" strokeWidth="1.6" />
      <rect x="44" y="34" width="26" height="16" rx="2" stroke="#D1C4FF" strokeWidth="1.2" />
      <rect x="96" y="18" width="66" height="42" rx="4" fill="rgba(156,123,255,0.18)" stroke="#9C7BFF" strokeWidth="1.6" />
      <rect x="112" y="28" width="28" height="17" rx="2" stroke="#D1C4FF" strokeWidth="1.2" />
    </svg>
  );
}
