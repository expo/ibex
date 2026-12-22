// The incident dashboard as a client-side React app on the production `react-reconciler`,
// with an in-memory host instead of a DOM. Mounts, updates through hooks, context and keyed
// lists, and unmounts. `runReconcilerDashboard` returns the final tree and host operations.
import { flushTasks, scheduleTask } from './manual-scheduler';
import * as React from 'react';
import Reconciler from 'react-reconciler';
import {
  type Action,
  type DashboardState,
  type Incident,
  createDashboardComponents,
  createInitialState,
  dashboardReducer,
  filterAndSort,
  SAMPLE_ACTIONS,
} from './sloppy-react-dashboard';

const { createContext, memo, startTransition, useCallback, useContext, useEffect, useLayoutEffect, useMemo, useReducer, useRef, useState } = React;

// ---- In-memory host ----

type HostText = { text: string };
type HostNode = { type: string; props: Record<string, any>; children: Array<HostNode | HostText> };

const DEFAULT_PRIORITY = 32;
const NO_PRIORITY = 0;
const HOST_CONTEXT = {};
const ops = { create: 0, text: 0, append: 0, insert: 0, remove: 0, update: 0, setText: 0, commit: 0 };
let updatePriority = NO_PRIORITY;

function detach(parent: HostNode, child: HostNode | HostText): void {
  const at = parent.children.indexOf(child);
  if (at >= 0) parent.children.splice(at, 1);
}
function append(parent: HostNode, child: HostNode | HostText): void {
  ops.append++;
  detach(parent, child);
  parent.children.push(child);
}
function insertBefore(parent: HostNode, child: HostNode | HostText, before: HostNode | HostText): void {
  ops.insert++;
  detach(parent, child);
  parent.children.splice(parent.children.indexOf(before), 0, child);
}
function remove(parent: HostNode, child: HostNode | HostText): void {
  ops.remove++;
  detach(parent, child);
}

const renderer = Reconciler({
  rendererPackageName: 'memory-host',
  rendererVersion: '1.0.0',
  isPrimaryRenderer: true,
  supportsMutation: true,
  supportsPersistence: false,
  supportsHydration: false,
  supportsMicrotasks: true,
  scheduleMicrotask: scheduleTask,
  scheduleTimeout: undefined,
  cancelTimeout: undefined,
  noTimeout: -1,
  NotPendingTransition: null,
  HostTransitionContext: createContext(null),
  getRootHostContext: () => HOST_CONTEXT,
  getChildHostContext: (parent: object) => parent,
  getPublicInstance: (instance: HostNode) => instance,
  prepareForCommit: () => null,
  resetAfterCommit: () => { ops.commit++; },
  shouldSetTextContent: (_type: string, props: any) =>
    typeof props.children === 'string' || typeof props.children === 'number',
  createInstance(type: string, props: any): HostNode {
    ops.create++;
    return { type, props, children: [] };
  },
  createTextInstance(text: string): HostText {
    ops.text++;
    return { text };
  },
  appendInitialChild: (parent: HostNode, child: HostNode | HostText) => { parent.children.push(child); },
  finalizeInitialChildren: () => false,
  appendChild: append,
  appendChildToContainer: append,
  insertBefore,
  insertInContainerBefore: insertBefore,
  removeChild: remove,
  removeChildFromContainer: remove,
  clearContainer: (container: HostNode) => { container.children.length = 0; },
  resetTextContent() {},
  commitTextUpdate(node: HostText, _previous: string, text: string) {
    ops.setText++;
    node.text = text;
  },
  commitUpdate(node: HostNode, _type: string, previous: any, props: any) {
    node.props = props;
    for (const name in props) {
      if (props[name] !== previous[name] && (name !== 'children' || typeof props[name] !== 'object')) ops.update++;
    }
  },
  detachDeletedInstance() {},
  preparePortalMount() {},
  getInstanceFromNode: () => null,
  beforeActiveInstanceBlur() {},
  afterActiveInstanceBlur() {},
  prepareScopeUpdate() {},
  getInstanceFromScope: () => null,
  setCurrentUpdatePriority: (priority: number) => { updatePriority = priority; },
  getCurrentUpdatePriority: () => updatePriority,
  resolveUpdatePriority: () => updatePriority || DEFAULT_PRIORITY,
  resolveEventType: () => null,
  resolveEventTimeStamp: () => -1.1,
  shouldAttemptEagerTransition: () => false,
  trackSchedulerEvent() {},
  requestPostPaintCallback() {},
  resetFormInstance() {},
  maySuspendCommit: () => false,
  maySuspendCommitOnUpdate: () => false,
  maySuspendCommitInSyncRender: () => false,
  preloadInstance: () => true,
  startSuspendingCommit: () => null,
  suspendInstance() {},
  suspendOnActiveViewTransition() {},
  waitForCommitToBeReady: () => null,
  getSuspendedCommitReason: () => null,
} as any);

function serialize(node: HostNode | HostText): string {
  if ('text' in node) return node.text;
  let out = '<' + node.type;
  for (const name in node.props) {
    const value = node.props[name];
    if (name !== 'children' && typeof value !== 'function' && value != null) out += ` ${name}="${value}"`;
  }
  out += '>';
  if (node.children.length === 0 && typeof node.props.children !== 'object') out += node.props.children ?? '';
  for (const child of node.children) out += serialize(child);
  return out + `</${node.type}>`;
}

function hash(text: string): number {
  let h = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) h = Math.imul(h ^ text.charCodeAt(i), 0x01000193);
  return h >>> 0;
}

// ---- Application ----

const { Badge, Card, FilterBar, IncidentDrawer, IncidentRow, KpiStrip, ServiceRollup } = createDashboardComponents(React);

type Watch = { id: string; label: string };
type Feed = {
  listeners: Map<string, Set<(value: number) => void>>;
  subscribed: number;
  dropped: number;
};

const ThemeContext = createContext('dark');
const FeedContext = createContext<Feed>(null as any);
const DispatchContext = createContext<(action: Action) => void>(() => {});

function useFeed(id: string, initial: number): number {
  const feed = useContext(FeedContext);
  const [value, setValue] = useState(initial);
  useEffect(() => {
    let listeners = feed.listeners.get(id);
    if (!listeners) feed.listeners.set(id, (listeners = new Set()));
    listeners.add(setValue);
    feed.subscribed++;
    return () => {
      listeners.delete(setValue);
      feed.dropped++;
    };
  }, [feed, id]);
  return value;
}

const LiveLatency = memo(function LiveLatency({ id, initial }: { id: string; initial: number }) {
  const latency = useFeed(id, initial);
  const theme = useContext(ThemeContext);
  const peak = useRef(initial);
  useLayoutEffect(() => {
    if (latency > peak.current) peak.current = latency;
  }, [latency]);
  return (
    <span className={`live ${theme}`} data-trend={latency > peak.current ? 'up' : 'flat'}>
      {latency}ms
    </span>
  );
});

const QueueRow = memo(function QueueRow({ inc, selected, query }: { inc: Incident; selected: boolean; query: string }) {
  const dispatch = useContext(DispatchContext);
  const select = useCallback(() => dispatch({ type: 'SELECT_INCIDENT', id: inc.id }), [dispatch, inc.id]);
  return (
    <>
      <IncidentRow inc={inc} selected={selected} nowMs={1760000000000} query={query} />
      <tr className="live-row" onClick={select}>
        <td><LiveLatency id={inc.id} initial={inc.latencyP99Ms} /></td>
      </tr>
    </>
  );
});

const Kpis = memo(KpiStrip);
const Drawer = memo(IncidentDrawer);

const WatchItem = memo(function WatchItem({ watch, onRemove }: { watch: Watch; onRemove: (id: string) => void }) {
  const theme = useContext(ThemeContext);
  const [renders, bump] = useReducer((n: number) => n + 1, 0);
  useEffect(bump, [theme]);
  return (
    <li className={`watch ${theme}`} data-renders={renders}>
      <Badge tone="tag">{watch.label}</Badge>
      <button onClick={() => onRemove(watch.id)}>Remove</button>
    </li>
  );
});

type Controls = {
  dispatch: (action: Action) => void;
  setTheme: (theme: string) => void;
  setWatches: (update: (watches: Watch[]) => Watch[]) => void;
};

function App({ initial, feed, controls }: { initial: DashboardState; feed: Feed; controls: Controls }) {
  const [state, dispatch] = useReducer(dashboardReducer, initial);
  const [theme, setTheme] = useState('dark');
  const [watches, setWatches] = useState<Watch[]>([]);
  useLayoutEffect(() => {
    Object.assign(controls, { dispatch, setTheme, setWatches });
  }, [controls]);

  const { incidents, filters, auditLog, formErrors, tick } = state;
  const filtered = useMemo(() => filterAndSort(incidents, filters), [incidents, filters]);
  const start = (filters.page - 1) * filters.pageSize;
  const rows = useMemo(() => filtered.slice(start, start + filters.pageSize), [filtered, start, filters.pageSize]);
  const selected = useMemo(() => incidents.find((inc) => inc.id === filters.selectedId), [incidents, filters.selectedId]);
  const removeWatch = useCallback((id: string) => setWatches((list) => list.filter((watch) => watch.id !== id)), []);

  return (
    <ThemeContext value={theme}>
      <FeedContext value={feed}>
        <DispatchContext value={dispatch}>
          <main className={`app-shell theme-${theme}`} data-tick={tick}>
            <Kpis incidents={incidents} filtered={filtered} />
            <FilterBar filters={filters} total={filtered.length} showing={rows.length} />
            <ul className="watches">
              {watches.map((watch) => <WatchItem key={watch.id} watch={watch} onRemove={removeWatch} />)}
            </ul>
            {filters.activeTab === 'services' ? (
              <ServiceRollup incidents={filtered} />
            ) : filters.activeTab === 'audit' ? (
              <Card title="Audit Log" subtitle={`${auditLog.length} entries`}>
                {auditLog.map((entry, i) => <p key={i}>{entry.actor} {entry.action} {entry.target}</p>)}
              </Card>
            ) : (
              <table className="inc-table">
                <tbody>
                  {rows.map((inc) => (
                    <QueueRow key={inc.id} inc={inc} selected={inc.id === filters.selectedId} query={filters.query} />
                  ))}
                </tbody>
              </table>
            )}
            <Drawer inc={selected} nowMs={1760000000000} query={filters.query} formErrors={formErrors} />
          </main>
        </DispatchContext>
      </FeedContext>
    </ThemeContext>
  );
}

// ---- Scenario ----

export function runReconcilerDashboard(seedJson: string): string {
  for (const name in ops) ops[name as keyof typeof ops] = 0;
  const initial = createInitialState(seedJson);
  const feed: Feed = { listeners: new Map(), subscribed: 0, dropped: 0 };
  const controls = {} as Controls;
  const container: HostNode = { type: 'root', props: {}, children: [] };
  const fail = (error: unknown) => { throw error; };
  const root = renderer.createContainer(container, 1, null, false, null, '', fail, fail, fail, null);

  renderer.updateContainer(<App initial={initial} feed={feed} controls={controls} />, root, null, null);
  flushTasks();

  SAMPLE_ACTIONS.forEach((action, step) => {
    controls.dispatch(action);
    flushTasks();

    // Live values arrive in small batches and touch only a few rows.
    for (let tick = 0; tick < 6; tick++) {
      for (let i = tick; i < initial.incidents.length; i += 9) {
        const inc = initial.incidents[i];
        feed.listeners.get(inc.id)?.forEach((notify) => notify(inc.metrics[(step + tick) % inc.metrics.length]));
      }
      flushTasks();
    }

    // Insert at the front, move the last item to the front, then drop one from the middle.
    controls.setWatches((list) => [{ id: `w${step}`, label: `watch ${step}` }, { id: `x${step}`, label: `extra ${step}` }, ...list]);
    flushTasks();
    controls.setWatches((list) => [list[list.length - 1], ...list.slice(0, -1)]);
    flushTasks();
    startTransition(() => controls.setWatches((list) => list.filter((_, i) => i !== list.length >> 1)));
    flushTasks();
    if (step % 5 === 4) {
      controls.setTheme(step % 2 ? 'light' : 'dark');
      controls.setWatches((list) => [...list].reverse());
      flushTasks();
    }
  });

  const tree = serialize(container);
  renderer.updateContainer(null, root, null, null);
  flushTasks();
  return `tree=${tree.length}:${hash(tree)} ops=${Object.values(ops).join(',')} effects=${feed.subscribed}/${feed.dropped} left=${container.children.length}`;
}
