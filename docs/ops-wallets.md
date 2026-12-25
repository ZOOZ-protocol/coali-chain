# Wallets ops par application (modèle A)

## Qui paie quoi

| Action | Qui paie (défaut) |
|--------|-------------------|
| Transfert / tip user → user | **Wallet user** (téléphone signe) |
| Vote / trust / KYC on-chain | **Wallet ops de l’app** |
| Si l’app a des **channels** | **Le channel** paie (sauf config contraire) |
| Option future (app ou channel) | Chaque **user** paie son propre vote |

Fondation / protocole : wallets **séparés** (sudo, faucet, attester protocole). Pas mélangés avec une marque blanche.

## Adresses testnet (publiques)

| Rôle | Adresse | Notes |
|------|---------|--------|
| **Israel 3 ops** | `5HZ3BvwCk44iArgPpTb3tGNCccqLZNad5b7PqCaLmrKmfe53` | Top-up initial **100 000 ZOOZ** (2026-11-18). Attester ledger + identity. |
| **Emunify ops** (intérim) | `5EtBSz7GZiGQzzVm7YuK1AwfFCgD19BggYyiaJuE5qWSUsTD` | Aujourd’hui = clé welcome Emunify. À séparer proprement du protocole. |
| Protocol attester | `5Ece69BkcArVJVVRhrezvMYFf6rtyT5ohsyRChqizQhEFcxM` | Chaîne / preuves partagées historiques — **pas** le fonds d’une app. |
| Faucet | `5Gxe4rSwUpDXHkZQxw48uweZGpXvJLL4EWqHAsUkQJvg16at` | Testnet faucet |

Seeds : `deploy/secrets/*-ops.json` (**gitignored**). Jamais dans le repo ni dans l’admin UI.

## Relayer

- **Emunify** : projet Supabase `wtxpsjemjnbmuljpefpm` + ses clés.
- **Israel 3** : projet `ehmbrpmtcyekunnxecvc` + `israel3-ops` comme `ATTESTER_URI` / `WELCOME_URI` / identity (testnet).

Un process (ou env file) **par app**. Ne jamais pointer le relayer Israel 3 vers Emunify et inversement.

## Admin app

Dans `/admin/wallet` : onglet **Ops** = solde on-chain lecture seule + adresse + lien explorateur.  
Onglet principal = ledger **de cette app seulement** (DB séparée = compartimentation).

## zooz.network/admin (vue fondation)

Route locale `/admin` : onglets fondateur / fondation / apps écosystème, labels d’adresses, liens vers l’explorateur — **sans** second indexeur.

**Pas encore en prod** tant que `zooz-network` n’est pas redéployé.  
**Auth téléphone + menu “ajouter des admins”** (lecture / full / signature) = à faire ensuite, comme sur les apps.

### Relayer Israel 3 (ops)

1. Fichier `deploy/relayer/relayer.israel3.env` (gitignored) — URL Israel 3 + **service_role** + clés ops.
2. Sur le serveur validateur (`/opt/coali/relayer`) :  
   `docker compose --profile israel3 up -d relayer-israel3`  
   Conteneur : `coali-relayer-israel3` (à côté de `coali-relayer` Emunify).
3. DB Israel 3 : `platform_settings.chain_ledger.enabled_networks` doit contenir `"testnet"` (sinon le relayer logue « publication disabled »).
4. **Scan / explorer labels** : redéployer le service `coali-scan` (fichier `deploy/rpc/docker-compose.yml` → `LABELS`) pour que l’explorateur affiche « Israel 3 ops » / « Emunify ops » / « Protocol attester ».

## Mainnet

Même modèle ; secrets dans un coffre (pas seulement fichiers locaux).
