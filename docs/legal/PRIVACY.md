# Politique de confidentialité

**Responsable de traitement :** Nicolas GIRARD, nicolas.girard.e@gmail.com.

## Ce que le service d'annuaire conserve

Le service d'annuaire ne reçoit aucun contenu lisible de vos fichiers. Vos fichiers sont chiffrés sur votre appareil avant de le quitter. Il ne reçoit une adresse e-mail que si vous en liez une à votre compte.

| Donnée | Pourquoi | Durée |
|---|---|---|
| Nom de compte, identifiant, clé publique, date d'inscription | Trouver un compte et vérifier ses signatures | Jusqu'à la suppression du compte |
| Appareils du compte, espace offert, date, retrait éventuel | Savoir quels appareils parlent pour le compte et combien d'espace il offre | Un appareil retiré reste inscrit comme retiré |
| Adresse IP de l'appareil, date, disponibilité | Que vos machines et les hôtes vous joignent | Effacée après 30 jours de silence |
| Qui a invité qui | Le fonctionnement des invitations, si vous en utilisez une | Jusqu'à son effacement |
| Avis de départ signé, compte supprimé signé | Prouver un retrait ou une suppression aux autres machines | Conservés : le nom y figure, couvert par la signature |
| Nom retiré | Éviter qu'un autre reprenne un nom libéré | Jusqu'à son échéance |
| Suspension d'un compte | Traiter un abus | Jusqu'à sa levée |
| Conteneur de récupération scellé, 4096 octets au plus, si vous l'activez | Restaurer votre compte avec votre phrase secrète | Supprimé avec le compte |
| Nom et compteur d'essais de récupération | Limiter les essais | Effacés avec l'âge et avec le compte |
| Adresse e-mail, si vous en liez une, et si elle est vérifiée | Vous envoyer le code qui la vérifie, le code qu'une récupération par phrase secrète demande ensuite, et votre nom de compte si vous le demandez | Jusqu'à son retrait ou la suppression du compte |
| Empreinte du code envoyé, son échéance, ses essais | Vérifier le code que vous tapez | Quinze minutes au plus, ou jusqu'à son usage |

## Ce que voient les autres membres

- **Une machine qui offre de l'espace** est présentée à d'autres membres par le service d'annuaire : son adresse, son identifiant d'appareil, son compte et l'espace offert. Éteindre « Contribuer au réseau » retire cette présentation.
- **Un membre qui connaît votre nom de compte** peut demander au service d'annuaire les adresses de vos machines.
- **Une machine qui garde vos copies** voit votre identifiant de compte et d'appareil, votre adresse IP, les tailles et les heures, jamais le contenu.
- **Une machine qui relaie** voit des données chiffrées, les appareils, les adresses IP, les heures et les volumes.

## La position de vos machines

Une machine ne dit où elle est que si vous l'activez sur elle, dans « Où sont mes machines » ou avec `itsanas locate` : désactivé au départ, à une dizaine de kilomètres près ou exactement, au choix. La position vient du système de la machine, ou de vous si vous l'écrivez. Elle est chiffrée avec la clé de votre compte et ne va qu'à vos autres machines : ni le service d'annuaire, ni les autres membres, ni les machines qui gardent vos copies ne la reçoivent. Seule la dernière est gardée, sans historique. Désactiver l'option l'efface sur la machine, puis sur chacune des autres à leur prochaine synchronisation.

« S'y rendre » ouvre l'application de cartes que vous choisissez sur Android, Plans sur iPhone et Google Maps sur un ordinateur ou un téléphone Android sans application de cartes : ce service reçoit alors ce point et votre adresse IP. « Ouvrir dans Google Maps » ouvre Google Maps, qui reçoit alors toutes les positions des dernières 24 heures et votre adresse IP. Rien ne les ouvre sans votre geste.

## Les e-mails

Les messages partent par Mailjet, sous-traitant de l'envoi : Mailjet reçoit l'adresse, l'objet et le texte de chaque message, qui contient un code ou votre nom de compte. Aucun message ne contient de clé ni de contenu de fichier.

## Sur le téléphone

Une fois par jour à l'ouverture, et à chaque ouverture des réglages, l'application demande à GitHub si une nouvelle version existe. GitHub, aux États-Unis, reçoit alors votre adresse IP et le modèle de l'appareil. L'application le dit dans « Mises à jour ».

## Vos droits

Vous pouvez supprimer votre compte depuis les réglages ou avec `itsanas delete-account`. Pour accéder à vos données, les rectifier, vous opposer à un traitement ou poser une question, écrivez à nicolas.girard.e@gmail.com. Vous pouvez saisir la CNIL.

Le traitement repose sur la fourniture du service que vous demandez en créant un compte.
