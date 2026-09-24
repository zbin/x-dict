#!/usr/bin/env bun

import { DictionaryService } from './dictionary'

function usage(): never {
  console.error('Usage: x-dict <word> [--dict <directory>] [--json]')
  process.exit(2)
}

const arguments_ = process.argv.slice(2)
const directoryFlag = arguments_.indexOf('--dict')
const json = arguments_.includes('--json')
const word = arguments_.find((argument, index) => argument !== '--json' && index !== directoryFlag && index !== directoryFlag + 1)
const directory = directoryFlag === -1 ? undefined : arguments_[directoryFlag + 1]

if (!word || (directoryFlag !== -1 && !directory)) usage()

const service = new DictionaryService(directory)
try {
  const results = service.lookup(word)
  if (json) {
    console.log(JSON.stringify(results, null, 2))
  } else if (results.length === 0) {
    console.error(`No definition found for: ${word}`)
    process.exitCode = 1
  } else {
    for (const [index, result] of results.entries()) {
      if (index > 0) console.log('\n' + '─'.repeat(72) + '\n')
      console.log(`${result.word} — ${result.dictionary.name}\n`)
      console.log(result.definition.replace(/<[^>]+>/g, ' ').replace(/\s+/g, ' ').trim())
    }
  }
} finally {
  service.close()
}
