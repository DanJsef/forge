import { type ReactNode, useEffect, useRef, useState } from 'react';
import type { ForgeApi } from './api';
import { errorMessage } from './errorMessage';
import type { AgentRuntime, AgentSelection } from './generated/contracts';
import type { ClaudeCodeModel, ExecutionChoices } from './generated/orchestration';

type Catalog = { choices?: ExecutionChoices; problem?: string };
export type ClaudeCodeCatalog = { models?: ClaudeCodeModel[]; problem?: string };
type RequestCache = {
  api: object;
  version: number;
  runtimeVersion: number;
  choices: Map<string, Promise<ExecutionChoices>>;
  claudeCode?: Promise<ClaudeCodeModel[]>;
};

export const runtimeLabels: Record<AgentRuntime, string> = { pi: 'Pi', claude_code: 'Claude Code' };
export const usesClaudeCode = (selection: AgentSelection) => selection.runtime === 'claude_code';
/** How an empty model or reasoning selection reads for its runtime. */
export const inheritLabel = (selection: AgentSelection) =>
  usesClaudeCode(selection) ? 'Inherit Claude Code settings' : 'Inherit native';

function sharedRequests(
  cache: { current: RequestCache | undefined },
  api: object,
  version: number,
  runtimeVersion: number,
): RequestCache {
  const current = cache.current;
  if (current?.api === api && current.version === version && current.runtimeVersion === runtimeVersion) return current;
  return (cache.current = { api, version, runtimeVersion, choices: new Map() });
}

const noCatalogs: Record<string, Catalog> = {};
const noModels: ClaudeCodeCatalog = {};

export function useExecutionChoices(
  api: Pick<ForgeApi, 'executionChoices' | 'claudeCodeModels'>,
  selections: AgentSelection[] | null,
  runtimeVersion: number,
  visible: boolean,
) {
  const [version, setVersion] = useState(0);
  // Requests are shared until the API, a refresh or a runtime change invalidates them.
  const cache = useRef<RequestCache>(undefined);
  const keys = JSON.stringify([
    ...new Set([
      '',
      ...(selections ?? []).filter((selection) => !usesClaudeCode(selection)).map((selection) => selection.model ?? ''),
    ]),
  ]);
  // Answers are tagged with the read they belong to, so a new read never shows the previous catalogs.
  const choicesKey = JSON.stringify([keys, version, runtimeVersion]);
  const [choicesRead, setChoicesRead] = useState<{ key: string; catalogs: Record<string, Catalog> }>();
  const catalogs = choicesRead?.key === choicesKey ? choicesRead.catalogs : noCatalogs;
  useEffect(() => {
    if (!visible) return;
    let active = true;
    const answer = (key: string, catalog: Catalog) =>
      setChoicesRead((read) => ({
        key: choicesKey,
        catalogs: { ...(read?.key === choicesKey ? read.catalogs : {}), [key]: catalog },
      }));
    const requests = sharedRequests(cache, api, version, runtimeVersion);
    for (const key of JSON.parse(keys) as string[]) {
      let request = requests.choices.get(key);
      if (!request) {
        request = api.executionChoices(key || null);
        requests.choices.set(key, request);
      }
      void request.then(
        (choices) => {
          if (active) answer(key, { choices });
        },
        (error) => {
          if (active) answer(key, { problem: errorMessage(error, 'Pi choices could not be loaded.') });
        },
      );
    }
    return () => {
      active = false;
    };
  }, [api, keys, version, runtimeVersion, visible, choicesKey]);
  const needsClaudeCode = (selections ?? []).some(usesClaudeCode);
  const modelsKey = `${version}\n${runtimeVersion}`;
  const [modelsRead, setModelsRead] = useState<{ key: string; catalog: ClaudeCodeCatalog }>();
  const claudeCode = modelsRead?.key === modelsKey ? modelsRead.catalog : noModels;
  useEffect(() => {
    if (!visible || !needsClaudeCode) return;
    let active = true;
    const shared = sharedRequests(cache, api, version, runtimeVersion);
    shared.claudeCode ??= api.claudeCodeModels();
    void shared.claudeCode.then(
      (models) => {
        if (active) setModelsRead({ key: modelsKey, catalog: { models } });
      },
      (error) => {
        if (active)
          setModelsRead({
            key: modelsKey,
            catalog: { problem: errorMessage(error, 'Claude Code models could not be loaded.') },
          });
      },
    );
    return () => {
      active = false;
    };
  }, [api, version, runtimeVersion, needsClaudeCode, visible, modelsKey]);
  return { catalogs, claudeCode, refreshChoices: () => setVersion((current) => current + 1) };
}

// shortcut: Claude Code 2.1.335's effort levels, offered while the model is inherited or unlisted; preparation checks them against the resolved model. Read the inherited model's levels if they diverge.
const claudeCodeEffort = ['low', 'medium', 'high', 'xhigh', 'max'];

export function ExecutionSelections({
  role,
  name,
  selection,
  catalogs,
  claudeCode,
  onChange,
}: {
  role: string;
  name: string;
  selection: AgentSelection;
  catalogs: Record<string, Catalog>;
  claudeCode: ClaudeCodeCatalog;
  onChange: (patch: Partial<AgentSelection>) => void;
}) {
  const runtime = (
    <div className="field runtime-field">
      <label htmlFor={`${role}-runtime`}>{name} runtime</label>
      {/* Model and reasoning only have meaning for one runtime, so switching clears them. */}
      <select
        id={`${role}-runtime`}
        value={selection.runtime}
        onChange={(event) => onChange({ runtime: event.target.value as AgentRuntime, model: null, reasoning: null })}
      >
        {Object.entries(runtimeLabels).map(([value, label]) => (
          <option key={value} value={value}>
            {label}
          </option>
        ))}
      </select>
    </div>
  );
  if (usesClaudeCode(selection)) {
    const models = claudeCode.models;
    const effort =
      models?.find((model) => model.value === selection.model)?.supported_effort_levels ?? claudeCodeEffort;
    return (
      <div className="profile-selections">
        {runtime}
        <div className="field">
          <label htmlFor={`${role}-model`}>{name} model selection</label>
          <select
            id={`${role}-model`}
            value={selection.model ?? ''}
            onChange={(event) => onChange({ model: event.target.value || null })}
          >
            <option value="">Inherit from Claude Code</option>
            {selection.model !== null && !models?.some((model) => model.value === selection.model) && (
              <option value={selection.model} disabled>
                Saved: {selection.model}
              </option>
            )}
            {models?.map((model) => (
              <option key={model.value} value={model.value}>
                {model.display_name || model.value}
                {model.description && ` · ${model.description}`}
              </option>
            ))}
          </select>
          {!models && (
            <small>{claudeCode.problem ?? 'Loading Claude Code models…'} You can still choose inheritance.</small>
          )}
        </div>
        <div className="field">
          <label htmlFor={`${role}-reasoning`}>{name} reasoning selection</label>
          <select
            id={`${role}-reasoning`}
            value={selection.reasoning ?? ''}
            onChange={(event) => onChange({ reasoning: event.target.value || null })}
          >
            <option value="">Inherit from Claude Code</option>
            {selection.reasoning !== null && !effort.includes(selection.reasoning) && (
              <option value={selection.reasoning} disabled>
                Saved: {selection.reasoning}
              </option>
            )}
            {effort.map((level) => (
              <option key={level} value={level}>
                {level}
              </option>
            ))}
          </select>
          <small>
            Claude Code effort. Preparation checks the model and effort with Claude Code; nothing is substituted.
          </small>
        </div>
      </div>
    );
  }
  return (
    <PiSelections
      role={role}
      name={name}
      selection={selection}
      catalogs={catalogs}
      onChange={onChange}
      runtime={runtime}
    />
  );
}

function PiSelections({
  role,
  name,
  selection,
  catalogs,
  onChange,
  runtime,
}: {
  role: string;
  name: string;
  selection: AgentSelection;
  runtime: ReactNode;
  catalogs: Record<string, Catalog>;
  onChange: (patch: Partial<AgentSelection>) => void;
}) {
  const models = catalogs['']?.choices?.models.map((model) => `${model.provider}/${model.id}`);
  const selected = catalogs[selection.model ?? ''];
  const levels = selected?.choices?.supported_reasoning;
  return (
    <div className="profile-selections">
      {runtime}
      {(['model', 'reasoning'] as const).map((field) => {
        const values = field === 'model' ? models : levels;
        const saved = selection[field];
        const unavailable = saved !== null && values !== undefined && !values.includes(saved);
        return (
          <div className="field" key={field}>
            <label htmlFor={`${role}-${field}`}>
              {name} {field} selection
            </label>
            <select
              id={`${role}-${field}`}
              value={saved ?? ''}
              aria-invalid={unavailable}
              onChange={(event) => onChange({ [field]: event.target.value || null })}
            >
              <option value="">Inherit from Pi</option>
              {saved !== null && !values?.includes(saved) && (
                <option value={saved} disabled>
                  {unavailable ? 'Unavailable' : 'Saved'}: {saved}
                </option>
              )}
              {values?.map((value) => (
                <option key={value} value={value}>
                  {value}
                </option>
              ))}
            </select>
            {!values && (
              <small>
                {field === 'model'
                  ? 'Pi model choices are not loaded.'
                  : 'Thinking choices are not loaded for this model.'}{' '}
                You can still choose inheritance.
              </small>
            )}
            {unavailable && (
              <small role="alert">
                {saved} is unavailable. Choose another value or inherit from Pi; no fallback was applied.
              </small>
            )}
          </div>
        );
      })}
      {selection.model !== null && selected?.problem && (
        <p className="callout danger" role="alert">
          {selected.problem}
        </p>
      )}
      {selection.model !== null &&
        selected?.choices?.problems.map((problem) => (
          <p className="callout danger" role="alert" key={problem}>
            {problem}
          </p>
        ))}
    </div>
  );
}
