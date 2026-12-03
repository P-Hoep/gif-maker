interface BrandMarkProps {
  size?: number;
  className?: string;
}

export function BrandMark({ size = 24, className }: BrandMarkProps) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 40 40"
      fill="none"
      xmlns="http://www.w3.org/2000/svg"
      className={className}
      aria-hidden="true"
    >
      <rect width="40" height="40" rx="10" fill="#EE713F" />
      <rect x="8" y="13.5" width="24" height="13" rx="6.5" fill="none" stroke="#FFFFFF" strokeWidth="2.75" opacity="0.55" />
      <path d="M 25.5 13.5 H 14.5 A 6.5 6.5 0 0 0 14.5 26.5" fill="none" stroke="#FFFFFF" strokeWidth="2.75" strokeLinecap="round" />
      <circle cx="25.5" cy="13.5" r="3.4" fill="#FFFFFF" stroke="#EE713F" strokeWidth="1.6" />
    </svg>
  );
}
