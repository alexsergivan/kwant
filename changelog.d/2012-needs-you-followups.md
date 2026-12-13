### Fixed
- Signing in to one site on a shared host (`a.github.io`, `shop.vercel.app`, `netlify.app`, `pages.dev`,
  `herokuapp.com`, `web.app`, `firebaseapp.com`, and `co.za` addresses) no longer closes another site's sign-in step
  there; the "While you were away" list moves a failed hand-off that was dealt with later to Finished, as the Inbox
  does; and a retried board task counts as dealing with a failure only when it got to review after it (#2012)
