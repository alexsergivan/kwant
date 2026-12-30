### Fixed
- On a Linux server with your own domain, running the one-line installer again with the same version keeps kwnt's right to use ports 80 and 443, so `setcap` isn't undone (#3409)
- When kwant can't use ports 80 and 443 yet, the installer says what is enough: with a service you run `setcap` and kwant starts by itself, otherwise you run the installer again (#3409)
