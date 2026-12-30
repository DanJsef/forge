import { useState } from 'react';

const OTHER = '\u0000other';

/** Choose a remote branch as last fetched, or type one that has not been fetched yet. */
export function RemoteBranchField({
  names,
  value,
  placeholder,
  onChange,
}: {
  names: string[];
  value: string;
  placeholder: string;
  onChange(branch: string): void;
}) {
  const [typing, setTyping] = useState(false);
  const other = typing || (value !== '' && !names.includes(value));
  return (
    <>
      <label className="field">
        <span>Remote branch</span>
        <select
          value={other ? OTHER : value}
          onChange={(event) => {
            const next = event.target.value;
            setTyping(next === OTHER);
            onChange(next === OTHER ? '' : next);
          }}
        >
          <option value="">{placeholder}</option>
          {names.map((name) => (
            <option key={name} value={name}>
              {name}
            </option>
          ))}
          <option value={OTHER}>Other branch</option>
        </select>
      </label>
      {other && (
        <label className="field">
          <span>Remote branch name</span>
          <input value={value} onChange={(event) => onChange(event.target.value.trim())} autoFocus />
        </label>
      )}
    </>
  );
}
