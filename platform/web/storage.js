// Copyright © The Daybrite Project
// SPDX-License-Identifier: GPL-2.0-or-later
export function register() {
  return {
    // The SQLite worker opens its file handles during page startup.
    day_plan_local_epoch(year, month, day, hour, minute) {
      const date = new Date(0);
      date.setFullYear(year, month - 1, day);
      date.setHours(hour, minute, 0, 0);
      // A DST transition can skip a local time. Match the native civil-time resolver.
      if (date.getFullYear() !== year || date.getMonth() !== month - 1 ||
          date.getDate() !== day || date.getHours() !== hour || date.getMinutes() !== minute) {
        return NaN;
      }
      return date.getTime() / 1000;
    },
    day_plan_retry_storage() { location.reload(); },
  };
}
