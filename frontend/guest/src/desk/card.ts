// santa-public v2: the Santa ready card's lazy chunk. main.ts hands DeskApp a loader for it, so no desk's first load
// carries it; it loads the first time a message has a `santa_ready` card. Its CSS ships beside it.
import './santa-card.css';
export { santaCard } from './santa-card';
