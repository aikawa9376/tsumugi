# Send phone images through the pasted-image path

Status: Accepted

## Context

The window saves prompt images on the work machine. The host knows how to
pass those images to each agent. A phone can reach the same host through the
paired gateway, as described in
`20261028-relay-a-paired-client-to-the-hosts-sockets-as-they-are.md`.
Phone originals can be large and carry location data.

## Decision

Prepare bounded images from pixels on the phone, then upload them through
the existing pasted-image ask and submit their paths as prompt attachments.

## Alternatives considered

- Put image bytes in a phone-specific prompt request. This would add a wire
  format and tie image transfer to the mutation that can type the prompt.
- Upload the originals and prepare them on the host. Their size and private
  metadata would cross the connection before the host could remove either.
- Raise the host's mutation limit for images. Preparing smaller images keeps
  uploads compatible with the paired work hosts already in use.

## Consequences

- Agent-specific image handling stays with the work host.
- An upload can fail before the phone attempts to type the prompt.
- The receiving agent sees a prepared copy of the image.
