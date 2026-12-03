#!/usr/bin/env swift
/// No-coordinate macOS Accessibility driver. Requires the target app to expose
/// actionable controls in the AX tree; it intentionally does not fall back to
/// pointer coordinates or synthetic keyboard events.
import ApplicationServices

struct DriverError: Error, CustomStringConvertible {
    let description: String
}

func fail(_ message: String) -> Never {
    fputs("error: \(message)\n", stderr)
    exit(1)
}

func usage() {
    print("""
Usage: macos-ui-driver.swift search --pid PID --query TEXT --expect TEXT [OPTIONS]

Run a no-coordinate macOS Accessibility search scenario.

Options:
  --timeout SECONDS       Result wait timeout, default: 15.
  --screenshot PATH       Capture the target window on failure.
  --capture-script PATH   Window capture tool path.

The driver uses AXUIElement attributes and AXPress only. It never emits mouse
coordinates or keyboard CGEvents, and it never activates the target process.
""")
}

func attribute(_ element: AXUIElement, _ name: String) -> AnyObject? {
    var value: CFTypeRef?
    guard AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success else {
        return nil
    }
    return value
}

func setAttribute(_ element: AXUIElement, _ name: String, _ value: CFTypeRef) -> AXError {
    AXUIElementSetAttributeValue(element, name as CFString, value)
}

func children(of element: AXUIElement) -> [AXUIElement] {
    attribute(element, kAXChildrenAttribute) as? [AXUIElement] ?? []
}

func findElement(
    _ root: AXUIElement,
    matching predicate: (AXUIElement) -> Bool,
    depth: Int = 0
) -> AXUIElement? {
    if predicate(root) { return root }
    guard depth < 16 else { return nil }
    for child in children(of: root) {
        if let match = findElement(child, matching: predicate, depth: depth + 1) {
            return match
        }
    }
    return nil
}

func stringAttribute(_ element: AXUIElement, _ name: String) -> String {
    attribute(element, name) as? String ?? ""
}

func treeText(_ root: AXUIElement) -> String {
    var text: [String] = []
    func visit(_ element: AXUIElement, _ depth: Int) {
        guard depth < 16 else { return }
        for attributeName in [kAXValueAttribute, kAXTitleAttribute, kAXDescriptionAttribute] {
            let value = stringAttribute(element, attributeName)
            if !value.isEmpty { text.append(value) }
        }
        for child in children(of: element) { visit(child, depth + 1) }
    }
    visit(root, 0)
    return text.joined(separator: "\n")
}

func captureFailure(pid: Int32, output: String?, script: String) {
    guard let output else { return }
    let task = Process()
    task.executableURL = URL(fileURLWithPath: script)
    task.arguments = ["--pid", String(pid), "-o", output]
    do {
        try task.run()
        task.waitUntilExit()
    } catch {
        fputs("warning: could not capture failure window: \(error)\n", stderr)
    }
}

var arguments = Array(CommandLine.arguments.dropFirst())
guard arguments.first == "search" else {
    usage()
    exit(2)
}
arguments.removeFirst()

var pid: Int32?
var query: String?
var expectedText: String?
var timeout = 15.0
var screenshot: String?
var captureScript = NSHomeDirectory() + "/.agents/skills/macos-window-screenshot/scripts/capture-window.sh"

while !arguments.isEmpty {
    let argument = arguments.removeFirst()
    guard !arguments.isEmpty || argument == "--help" else { fail("\(argument) requires a value") }
    switch argument {
    case "--pid": pid = Int32(arguments.removeFirst())
    case "--query": query = arguments.removeFirst()
    case "--expect": expectedText = arguments.removeFirst()
    case "--timeout": timeout = Double(arguments.removeFirst()) ?? 15.0
    case "--screenshot": screenshot = arguments.removeFirst()
    case "--capture-script": captureScript = arguments.removeFirst()
    case "--help": usage(); exit(0)
    default: fail("unknown option: \(argument)")
    }
}

guard AXIsProcessTrusted() else { fail("Accessibility permission is required for the current shell host") }
guard let pid, pid > 0, let query, let expectedText else { usage(); exit(2) }

let application = AXUIElementCreateApplication(pid)
let inputDeadline = Date().addingTimeInterval(timeout)
var input: AXUIElement?
while Date() < inputDeadline {
    input = findElement(application, matching: {
        stringAttribute($0, kAXIdentifierAttribute) == "x-dict.search"
            || stringAttribute($0, kAXDescriptionAttribute) == "词典查询"
    })
    if input != nil { break }
    RunLoop.current.run(until: Date().addingTimeInterval(0.1))
}
guard let input else {
    captureFailure(pid: pid, output: screenshot, script: captureScript)
    fail("could not find the x-dict search input through Accessibility")
}

guard setAttribute(input, kAXValueAttribute, query as CFString) == .success else {
    captureFailure(pid: pid, output: screenshot, script: captureScript)
    fail("could not set the search input value through Accessibility")
}

guard let submit = findElement(application, matching: {
    stringAttribute($0, kAXIdentifierAttribute) == "x-dict.search.submit"
        || stringAttribute($0, kAXDescriptionAttribute) == "提交词典查询"
}) else {
    captureFailure(pid: pid, output: screenshot, script: captureScript)
    fail("could not find the x-dict submit button through Accessibility")
}

guard AXUIElementPerformAction(submit, kAXPressAction as CFString) == .success else {
    captureFailure(pid: pid, output: screenshot, script: captureScript)
    fail("could not invoke the x-dict submit button through Accessibility")
}

let deadline = Date().addingTimeInterval(timeout)
while Date() < deadline {
    let text = treeText(application)
    if text.contains(expectedText) {
        print("search scenario passed: found \(expectedText)")
        exit(0)
    }
    RunLoop.current.run(until: Date().addingTimeInterval(0.1))
}

captureFailure(pid: pid, output: screenshot, script: captureScript)
fail("timed out waiting for accessibility text: \(expectedText)")
