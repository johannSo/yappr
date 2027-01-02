// How to use Yappr with the microphone button of another keyboard.

import { setup, useStatus, useSwitch, type Voice as Ways } from "../android";
import { Button, Page, Row, Section, Tag, Toggle } from "../parts";
import { chosenOf, transcriberOf, type Snapshot } from "../phone";

/** What the keyboard in use needs, or why it can't. */
const hint = ({ keyboard, reaches, method, requests }: Ways) => {
  switch (reaches) {
    case "method":
      return method
        ? "Tap its microphone to speak with Yappr"
        : "It works with Yappr. Turn on Yappr Voice below";
    case "request":
      return requests
        ? "It asks Google first. See below what to change in it"
        : "It works with Yappr. Turn on “Answer other apps” below";
    case "own":
      return "It only allows the voice input of its own maker. The bubble works with it";
    case "never":
      return "It has no microphone button. The bubble works with it";
    case "unknown":
      return keyboard
        ? "Yappr doesn’t know this one. Turn on both below and try its microphone"
        : "Choose the keyboard you want to keep";
  }
};

export const Voice = ({
  now,
  onBack,
}: {
  now: Snapshot;
  onBack: () => void;
}) => {
  const { microphone, voice } = useStatus();
  const { keyboard, method, requests, reaches, other } = voice;
  const answers = useSwitch("requests", requests, () => {});
  const computer = transcriberOf(now) ?? chosenOf(now);
  const lost =
    computer?.link === "not-paired" || computer?.link === "wrong-computer";
  const works =
    microphone &&
    !lost &&
    ((reaches === "method" && method) || (reaches === "unknown" && method && requests));
  return (
    <Page
      title="Your own keyboard"
      below="Keep it, and speak with Yappr through its microphone button"
      onBack={onBack}
    >
      <div className="rows">
        <Row
          title={keyboard ?? "Yappr’s keyboard is chosen"}
          below={hint(voice)}
          right={
            <Button size="small" onClick={() => setup?.showKeyboardPicker()}>
              Change
            </Button>
          }
        />
        {!microphone && (
          <Row
            title="Microphone"
            below="Choose “While using the app”"
            right={
              <Button
                size="small"
                onClick={() => setup?.requestPermission("microphone")}
              >
                Allow
              </Button>
            }
          />
        )}
        {lost && (
          <Row
            title={`${computer.name} doesn’t know this phone any more`}
            below="Forget it in Settings, then pair it with a new code"
          />
        )}
        {computer?.link === "off" && (
          <Row
            title={`${computer.name} is off`}
            below="What you say waits in History, where you can try again"
          />
        )}
      </div>
      {works && (
        <textarea
          className="input try"
          rows={3}
          placeholder="Tap here, then the microphone of your keyboard"
        />
      )}

      <Section>Most keyboards</Section>
      <div className="rows">
        <Row
          title="Yappr Voice"
          below="In Android’s list of keyboards. Yours changes to it while you speak, and back"
          right={
            method ? (
              <Tag tone="live">on</Tag>
            ) : (
              <Button size="small" onClick={() => setup?.openInputMethods()}>
                Turn on
              </Button>
            )
          }
        />
        {other && (
          <Row
            title={`${other} is on too`}
            below="Your keyboard may open that one instead. Turn it off if it does"
            right={
              <Button size="small" onClick={() => setup?.openInputMethods()}>
                Open
              </Button>
            }
          />
        )}
      </div>
      <p className="soft">
        For HeliBoard, FlorisBoard, AnySoftKeyboard, Unexpected Keyboard, Fossify
        Keyboard, Thumb-Key and Fcitx 5. If there is no microphone, turn it on in the
        settings of your keyboard.
      </p>

      <Section>SwiftKey</Section>
      <div className="rows">
        <Row
          title="Answer other apps"
          below="Apps with a microphone button may ask Yappr for a text. You always see it listen"
          right={
            <Toggle
              on={answers.on}
              label="Answer other apps"
              onChange={answers.change}
            />
          }
        />
      </div>
      <p className="soft">
        SwiftKey prefers Google. In SwiftKey’s settings under “Rich input”, turn off
        “Multi-modal voice typing”. In Android’s list of keyboards, turn off Google
        Voice Typing. If Android then asks which app to use, choose Yappr Voice.
        <br />
        If SwiftKey may not use the microphone itself, Yappr waits for one more tap.
        SwiftKey doesn’t say when a field is for a password. Don’t speak one.
      </p>

      <Section>Gboard and Samsung Keyboard</Section>
      <div className="rows">
        <Row
          title="They only allow their own"
          below="Their microphone opens the voice input of Google or Samsung, and no app can change that. Use Yappr’s bubble with them. It sits next to the text field"
        />
      </div>
    </Page>
  );
};
