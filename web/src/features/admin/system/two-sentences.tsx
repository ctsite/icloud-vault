import { Trans } from 'react-i18next'

/**
 * Two sentences in a row, each with its own style: a space between them
 * in English, none in Chinese (the translation decides).
 */
export function TwoSentences({
  first,
  second,
  firstClassName,
  secondClassName,
}: {
  first: string
  second: string
  firstClassName?: string
  secondClassName?: string
}) {
  return (
    <Trans
      i18nKey="<first>{first}</first> <second>{second}</second>"
      values={{ first, second }}
      components={{
        first: <span className={firstClassName} />,
        second: <span className={secondClassName} />,
      }}
    />
  )
}
