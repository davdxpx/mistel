/** Stroke paths of the 16px line icons, as the canvas defines them (design/mistel-app/gen.py). */
export const ICONS = {
  lib: 'M3 2.5h3v11H3zM7 2.5h3v11H7zM11.1 3.2l2.5.6-2.3 9.5-2.5-.6z',
  pack: 'M2.5 5 8 2.5 13.5 5v6.5L8 14l-5.5-2.5zM2.5 5 8 7.5 13.5 5M8 7.5V14',
  edit: 'M3 13l.8-3.3 6.9-6.9 2.5 2.5-6.9 6.9zM9.4 4.1l2.5 2.5',
  conv: 'M2.5 5.5h9.5L9.5 3M13.5 10.5H4L6.5 13',
  port: 'M4 2.5v11M4 9c0-3 2-4 5-4h3.5M10.5 3l2 2-2 2',
  rel: 'M2.5 2.5H8L13.5 8 8 13.5 2.5 8zM5.7 5.7h.1',
  test: 'M1.5 4.5h13v7h-13zM4.5 8h2.5M5.75 6.75v2.5M10.5 7.4h.1M11.8 8.7h.1',
  find: 'M6.8 2.8a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM9.8 9.8l3.7 3.7',
  set: 'M2.5 4.5h11M2.5 11.5h11M5.5 2.8v3.4M10.5 9.8v3.4',
  /* Added for the app, drawn in the same 16px grid and stroke. */
  file: 'M4 1.5h5.5L12.5 4.5v10h-8.5zM9.5 1.5v3h3',
  grid: 'M2.5 2.5h4v4h-4zM9.5 2.5h4v4h-4zM2.5 9.5h4v4h-4zM9.5 9.5h4v4h-4z',
  close: 'M4.5 4.5l7 7M11.5 4.5l-7 7',
  cmd: 'M3 5.5l3 2.5-3 2.5M8 11h5',
  chev: 'M6 4l4 4-4 4',
  check: 'M3.5 8.5l3 3 6-7',
} as const;

export type IconName = keyof typeof ICONS;
