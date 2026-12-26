FROM node:24-slim
WORKDIR /app
COPY package.json package-lock.json ./
RUN npm ci --omit=dev
COPY index.mjs alerts.mjs migrate-trust-keys.mjs voteCodec.mjs votePlan.mjs welcome.mjs chainTransfers.mjs mlDsa.mjs pqExtension.mjs registerPayload.mjs ./
USER node
CMD ["node", "index.mjs"]
