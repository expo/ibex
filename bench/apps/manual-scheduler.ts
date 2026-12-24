// Import before the `scheduler` package: it reads both globals when it loads.
// React's scheduled work then runs only from `flushTasks`, on a clock that never moves.
const tasks: Array<() => void> = [];
(globalThis as any).setImmediate = (task: () => void) => tasks.push(task);
(globalThis as any).performance = { now: () => 0 };

export function scheduleTask(task: () => void): void {
  tasks.push(task);
}

export function flushTasks(): void {
  for (let i = 0; i < tasks.length; i++) tasks[i]();
  tasks.length = 0;
}
