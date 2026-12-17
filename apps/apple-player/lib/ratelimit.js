'use strict';
// Token bucket, same shape as banana-ipc's RateLimiter: 240 burst, 120 per second.
const TOKEN = 1000;

class RateLimiter {
  constructor({ burst = 240, perSecond = 120 } = {}) {
    this.burst = burst * TOKEN;
    this.refillPerMs = perSecond; // one token is 1000 units, so perSecond units per ms is perSecond tokens per second
    this.balance = this.burst;
    this.last = 0;
  }

  take(nowMs) {
    const elapsed = Math.max(0, nowMs - this.last);
    this.last = Math.max(this.last, nowMs);
    this.balance = Math.min(this.burst, this.balance + elapsed * this.refillPerMs);
    if (this.balance < TOKEN) return false;
    this.balance -= TOKEN;
    return true;
  }
}

module.exports = { RateLimiter };
