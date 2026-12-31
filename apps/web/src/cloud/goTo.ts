/** Leaves the website for another page (the payment page). Its own module so that tests can watch it. */
export const goTo = (url: string): void => window.location.assign(url);
