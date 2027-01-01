// A suspended tab must not hold up another tab or run an expired callback.
let serial = 0
let active

export function held(ticket) {
    return active?.ticket === ticket
}

export function release(ticket) {
    if (!held(ticket)) return
    clearTimeout(active.timer)
    active.finish()
    active = undefined
}

export async function acquire(ready) {
    let ticket
    try {
        await navigator.locks.request("app.tables.library", () => new Promise(finish => {
            ticket = ++serial
            const timer = setTimeout(() => release(ticket), 5000)
            active = { ticket, finish, timer }
            ready(ticket)
        }))
    } catch {
        if (ticket) release(ticket)
        else ready(0)
    }
}

export function warn(message) {
    setTimeout(() => window.alert(message), 0)
}

// A pagehide handler cannot wait for a Web Lock. Only write a new,
// independent record here. The shared library stays behind the lock.
const draftPrefix = "app.tables.draft."

export function checkpoint(payload) {
    try {
        const key = draftPrefix + crypto.randomUUID()
        localStorage.setItem(key, payload)
        return key
    } catch {
        return undefined
    }
}

export function drafts() {
    const keys = []
    try {
        for (let i = 0; i < localStorage.length; i++) {
            const key = localStorage.key(i)
            if (key?.startsWith(draftPrefix)) keys.push(key)
        }
    } catch {}
    return keys
}

export function draft(key) {
    return localStorage.getItem(key)
}

export function forget(keys) {
    try {
        // A retry may know only one key of a batch another tab retired.
        // Preserve everything covered by that marker, including nested ones.
        const batch = new Set(keys)
        for (const key of batch) {
            const raw = localStorage.getItem(key)
            if (!raw) continue
            const [covered, edits] = JSON.parse(raw)
            if (edits.length) continue
            for (const older of covered) {
                if (typeof older === 'string' && older.startsWith(draftPrefix)) batch.add(older)
            }
        }
        // A single write retires the batch even if cleanup stops partway.
        const last = keys.pop()
        batch.delete(last)
        localStorage.setItem(last, JSON.stringify([[...batch], []]))
        for (const key of batch) localStorage.removeItem(key)
        localStorage.removeItem(last)
    } catch {}
}
