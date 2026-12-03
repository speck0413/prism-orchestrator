// Settings › AI tools and models › "Who does what" (design spec C6): the five kinds of work, the
// model each one uses (a model picker that also names the tool), and what each does when its
// usage runs out. A row writes every config key that stands for its decision (see rolesModel.ts).
import React from 'react';
import { Box, Typography } from '@mui/material';
import type { Theme } from '@mui/material/styles';
import { ModelPicker } from '../models/ModelPicker';
import {
  ROLE_ROWS,
  effectiveRow,
  readRow,
  rowDef,
  setRowFallback,
  setRowModel,
  type RoleRowDef,
} from './rolesModel';
import type { FallbackTarget, PrismConfig } from '../../types/prism';

interface RolesTableProps {
  workspaceRoot?: string;
  draft: PrismConfig;
  setDraft: React.Dispatch<React.SetStateAction<PrismConfig>>;
}

type FallbackMode = 'table' | 'wait' | 'pair';

function modeOf(target: FallbackTarget | null | undefined): FallbackMode {
  if (target === 'none') return 'wait';
  return target ? 'pair' : 'table';
}

/** The row's testid for its model: the ids the page has always had. */
function modelTestId(def: RoleRowDef): string {
  if (def.id === 'planning') return 'settings-planning-model-select';
  if (def.id === 'building') return 'settings-execution-model-select';
  return `settings-role-model-${def.role}`;
}

export const RolesTable: React.FC<RolesTableProps> = ({ workspaceRoot, draft, setDraft }) => {
  const active = draft.harness.active;
  const columns = 'minmax(170px, 1.1fr) minmax(230px, 1.4fr) minmax(190px, 1.2fr)';

  return (
    <Box
      data-testid="settings-section-roles"
      sx={(t: Theme) => ({
        p: 2.5,
        bgcolor: t.prism.surface.paper,
        border: `1px solid ${t.prism.border.hairline}`,
        borderRadius: `${t.prism.radius.card}px`,
        display: 'flex',
        flexDirection: 'column',
        gap: 1.5,
      })}
    >
      <Box>
        <Typography variant="subtitle1" component="h3">
          Who does what
        </Typography>
        <Typography sx={{ fontSize: '13px', color: 'text.secondary' }}>
          Which model does each kind of work, and what takes over when its usage runs out. Work with
          nothing to fall back on waits until usage is back; it does not fail.
        </Typography>
      </Box>

      <Box role="table" aria-label="Who does what" sx={{ display: 'flex', flexDirection: 'column' }}>
        <Box role="row" sx={{ display: 'grid', gridTemplateColumns: columns, gap: 1.5, py: 0.5, fontSize: '12px', color: 'text.secondary' }}>
          {['Kind of work', 'Model', 'When usage runs out'].map((h) => (
            <Box key={h} role="columnheader">
              {h}
            </Box>
          ))}
        </Box>
        {ROLE_ROWS.map((def) => {
          const own = readRow(draft, def.id);
          const eff = effectiveRow(draft, def.id);
          const mode = modeOf(own.fallback);
          const followsLabel = def.follows ? rowDef(def.follows).label : '';
          return (
            <Box
              key={def.id}
              role="row"
              data-testid={`role-row-${def.id}`}
              sx={(t: Theme) => ({
                display: 'grid',
                gridTemplateColumns: columns,
                gap: 1.5,
                alignItems: 'start',
                py: 1.25,
                borderTop: `1px solid ${t.prism.border.hairline}`,
              })}
            >
              <Box role="cell">
                <Typography data-testid={`settings-role-${def.role}`} title={def.keys} sx={{ fontSize: '13px', fontWeight: 600 }}>
                  {def.label}
                </Typography>
                <Typography sx={{ fontSize: '12px', color: 'text.secondary' }}>{def.help}</Typography>
              </Box>
              <Box role="cell">
                <ModelPicker
                  testId={modelTestId(def)}
                  label={`Model for ${def.label}`}
                  value={own.model}
                  harness={own.harness}
                  defaultHarness={active}
                  workspaceRoot={workspaceRoot}
                  compact={false}
                  inherit={def.follows ? { what: followsLabel, model: eff.model, harness: eff.harness } : undefined}
                  onChange={(choice) =>
                    setDraft((prev) =>
                      choice.model
                        ? setRowModel(prev, def.id, choice.model, choice.harness || prev.harness.active)
                        : setRowModel(prev, def.id, '', ''),
                    )
                  }
                />
              </Box>
              <Box role="cell" sx={{ display: 'flex', flexDirection: 'column', gap: 0.75 }}>
                <Box
                  component="select"
                  className="prism-select"
                  data-testid={`settings-role-fallback-${def.role}`}
                  aria-label={`When usage runs out: ${def.label}`}
                  value={mode}
                  title={`roles.${def.role}.fallback`}
                  onChange={(e) => {
                    const next = e.target.value as FallbackMode;
                    setDraft((prev) =>
                      setRowFallback(
                        prev,
                        def.id,
                        next === 'table' ? null : next === 'wait' ? 'none' : { harness: prev.harness.active, model: '' },
                      ),
                    );
                  }}
                  sx={selectSx}
                >
                  <option value="table">Follow the fallback rules</option>
                  <option value="wait">Wait until usage is back</option>
                  <option value="pair">Switch to another model…</option>
                </Box>
                {mode === 'pair' && own.fallback && own.fallback !== 'none' && (
                  <ModelPicker
                    testId={`settings-role-fallback-pair-${def.role}-model`}
                    label={`Switch ${def.label} to`}
                    value={own.fallback.model}
                    harness={own.fallback.harness}
                    defaultHarness={own.fallback.harness || active}
                    workspaceRoot={workspaceRoot}
                    compact
                    onChange={(choice) =>
                      setDraft((prev) =>
                        setRowFallback(prev, def.id, {
                          harness: choice.harness || (own.fallback as { harness: string }).harness,
                          model: choice.model,
                        }),
                      )
                    }
                  />
                )}
              </Box>
            </Box>
          );
        })}
      </Box>
    </Box>
  );
};

const selectSx = (t: Theme) => ({
  height: t.prism.control.default,
  fontSize: 13,
  bgcolor: t.prism.surface.paper,
  color: t.prism.text.primary,
  border: `1px solid ${t.prism.border.strong}`,
  borderRadius: `${t.prism.radius.control}px`,
  px: 0.75,
  width: '100%',
});
