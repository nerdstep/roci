import { expect, test } from 'bun:test'

import type { Change } from '@/api'

import { daysOf } from './changes'

const at = (day: number, hour = 12) => new Date(2026, 10, day, hour).getTime()
const change = (kind: Change['kind'], title: string, time: number, maker?: string): Change => ({
  at: time,
  kind,
  title,
  maker: maker ?? null,
  detail: null,
})
const days = (changes: Change[]) => daysOf(changes, (time) => `day ${new Date(time).getDate()}`)

test('one maker on one day is one line, led by the driver', () => {
  const [day, ...rest] = days([
    change('driver', 'Graphics Driver 1', at(25, 7), 'NVIDIA Corporation'),
    change('program', 'NVIDIA App', at(25, 8), 'NVIDIA'),
    change('program', 'Chrome', at(25, 9), 'Google LLC'),
  ])
  expect(rest).toEqual([])
  expect(day?.lines.map((l) => [l.title, l.detail, l.important])).toEqual([
    ['Chrome', null, false],
    ['Graphics Driver 1', 'With NVIDIA App', true],
  ])
})

test('the same maker on another day, or no maker, stays apart', () => {
  const found = days([
    change('program', 'A', at(2), 'Maker'),
    change('program', 'B', at(1), 'Maker'),
    change('program', 'C', at(1)),
    change('program', 'D', at(1)),
  ])
  expect(found.map((d) => d.lines.length)).toEqual([1, 3])
})

test('crashes on one day only need a count', () => {
  const [day] = days([change('crash', 'App', at(5, 13)), change('crash', 'App', at(5))])
  expect(day?.lines.map((l) => l.detail)).toEqual(['2 times'])
})

test('crashes of one app are one line, at the first', () => {
  const found = days([
    change('crash', 'App', at(9)),
    change('freeze', 'App', at(8)),
    change('crash', 'App', at(5)),
  ])
  expect(
    found.map((d) => [new Date(d.at).getDate(), d.lines[0]?.title, d.lines[0]?.detail]),
  ).toEqual([
    [8, 'App stopped responding', null],
    [5, 'App crashed', '2 times, the last on day 9'],
  ])
})
