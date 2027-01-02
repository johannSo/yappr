// Which computers transcribe, and which one is next if the first one can't. As
// crates/yappr/src/ui/order.rs has it, only for a phone.

import { Button, Icon, Page, Round, Row, Section, Tag } from "../parts";
import { sort, type Computer, type Snapshot } from "../phone";

/** Those in the list, the first choice first. */
export const orderOf = (now: Snapshot): Computer[] =>
  now.order.flatMap((who) => now.computers.filter((c) => c.id === who));

export const Order = ({
  now,
  onBack,
}: {
  now: Snapshot;
  onBack: () => void;
}) => {
  const used = orderOf(now);
  const others = now.computers.filter((c) => !used.includes(c));
  const swap = (at: number, other: number) => {
    const order = used.map((c) => c.id);
    [order[at], order[other]] = [order[other], order[at]];
    void sort(order);
  };
  const row = (c: Computer, below: string, right: React.ReactNode) => (
    <Row
      key={c.id}
      left={<Round name={c.laptop ? "laptop" : "computer"} />}
      title={
        <>
          {c.name} {c.link === "off" && <Tag tone="ring">off</Tag>}
          {c.id === now.transcriber && c.link === "connected" && (
            <Tag tone="live">in use</Tag>
          )}
        </>
      }
      below={c.no_model ? "Needs a model first" : below}
      right={right}
    />
  );
  return (
    <Page
      title="Transcribe on"
      below="If the first one can’t, the next one does it"
      onBack={onBack}
    >
      <div className="rows">
        {used.map((c, at) =>
          row(
            c,
            at === 0
              ? "The first choice"
              : at === 1
                ? `Takes over when ${used[0].name} can’t`
                : "Takes over when none of those above can",
            used.length > 1 && (
              <span className="moves">
                <button
                  type="button"
                  className="turned"
                  aria-label={`Move ${c.name} up`}
                  disabled={at === 0}
                  onClick={() => swap(at, at - 1)}
                >
                  <Icon name="down" size={24} />
                </button>
                <button
                  type="button"
                  aria-label={`Move ${c.name} down`}
                  disabled={at === used.length - 1}
                  onClick={() => swap(at, at + 1)}
                >
                  <Icon name="down" size={24} />
                </button>
                <button
                  type="button"
                  aria-label={`Don’t use ${c.name}`}
                  onClick={() =>
                    void sort(
                      used.filter((other) => other !== c).map((o) => o.id),
                    )
                  }
                >
                  <Icon name="close" size={20} />
                </button>
              </span>
            ),
          ),
        )}
      </div>
      {others.length > 0 && (
        <>
          <Section>Not used</Section>
          <div className="rows">
            {others.map((c) =>
              row(
                c,
                "Text can still appear there",
                <Button
                  size="small"
                  onClick={() => void sort([...used, c].map((o) => o.id))}
                >
                  Use
                </Button>,
              ),
            )}
          </div>
        </>
      )}
    </Page>
  );
};
