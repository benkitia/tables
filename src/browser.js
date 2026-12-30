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
