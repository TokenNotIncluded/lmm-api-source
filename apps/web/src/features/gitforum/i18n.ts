/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import i18next, { type i18n as I18nInstance } from 'i18next'

export const gitForumTranslations = {
  en: {
    'Choose a post that is not marked as a duplicate.':
      'Choose a post that is not marked as a duplicate.',
    'You do not have permission to manage this post.':
      'You do not have permission to manage this post.',
    'Open discussion': 'Open',
    'Completed discussion': 'Completed',
    'Duplicate discussion': 'Duplicate',
    'Closed discussion': 'Closed',
    'Manage post': 'Manage post',
    'Close as completed': 'Close as completed',
    'Close as duplicate': 'Close as duplicate',
    'Close post': 'Close post',
    'Reopen post': 'Reopen post',
    'Delete post': 'Delete post',
    'View original post': 'View original post',
    'Original post link or ID (optional)':
      'Original post link or ID (optional)',
    'Enter a link or ID for another post in this forum.':
      'Enter a link or ID for another post in this forum.',
    'This removes the post and its comments from the forum. They remain in public Git history.':
      'This removes the post and its comments from the forum. They remain in public Git history.',
    'This post is no longer available.': 'This post is no longer available.',
    'This post changed. Check its status and try again.':
      'This post changed. Check its status and try again.',
    'Original post not found.': 'Original post not found.',
    'Could not confirm the change. Refresh this post before trying again.':
      'Could not confirm the change. Refresh this post before trying again.',
    'No discussions yet': 'No discussions yet',
    'Read forum': 'Read forum',
    'New post': 'New post',
    Comment: 'Comment',
    'Remove like': 'Remove like',
    'Like this post': 'Like this post',
    'Posting as {{name}}': 'Posting as {{name}}',
    'Loading forum…': 'Loading forum…',
    'Unable to load the forum.': 'Unable to load the forum.',
    Retry: 'Retry',
    'Submitted. The forum updates after its next deployment.':
      'Submitted. The forum updates after its next deployment.',
    'View submission': 'View submission',
    'Share post': 'Share post',
    'Share comment': 'Share comment',
    'View original commit': 'View original commit',
    'Link copied': 'Link copied',
    'Copy this link': 'Copy this link',
    'View commit': 'View commit',
    'Read post': 'Read post',
    Title: 'Title',
    '{{count}} / 200 characters': '{{count}} / 200 characters',
    'Markdown text': 'Markdown text',
    'Posts and comments are public.': 'Posts and comments are public.',
    '{{count}} / 65,536 bytes': '{{count}} / 65,536 bytes',
    'Enter a title of 1–200 characters.': 'Enter a title of 1–200 characters.',
    'Enter Markdown text up to 64 KiB.': 'Enter Markdown text up to 64 KiB.',
    'Try again in {{seconds}} seconds.': 'Try again in {{seconds}} seconds.',
    'Submitting…': 'Submitting…',
    'Retry submission': 'Retry submission',
    'Submit post': 'Submit post',
    'Submit comment': 'Submit comment',
    Unlike: 'Unlike',
    Like: 'Like',
    'Write another post': 'Write another post',
    'Write another comment': 'Write another comment',
    'Invalid forum link.': 'Invalid forum link.',
    'Sign in again to continue.': 'Sign in again to continue.',
    'This submission conflicts with an existing record. Your draft has been kept.':
      'This submission conflicts with an existing record. Your draft has been kept.',
    'Please wait before submitting again.':
      'Please wait before submitting again.',
    'The submission was rejected. Check the title and text before retrying.':
      'The submission was rejected. Check the title and text before retrying.',
    'The result is uncertain. Retry the same submission to check it.':
      'The result is uncertain. Retry the same submission to check it.',
  },
  'zh-CN': {
    'Choose a post that is not marked as a duplicate.':
      '请换一个未标记为重复的原帖。',
    'You do not have permission to manage this post.': '你没有管理此帖的权限。',
    'Open discussion': '进行中',
    'Completed discussion': '已完成',
    'Duplicate discussion': '重复',
    'Closed discussion': '已关闭',
    'Manage post': '管理帖子',
    'Close as completed': '标记为已完成并关闭',
    'Close as duplicate': '标记为重复并关闭',
    'Close post': '关闭帖子',
    'Reopen post': '重新打开',
    'Delete post': '删除帖子',
    'View original post': '查看原帖',
    'Original post link or ID (optional)': '原帖链接或 ID（可选）',
    'Enter a link or ID for another post in this forum.':
      '请输入本论坛其他帖子的链接或 ID。',
    'This removes the post and its comments from the forum. They remain in public Git history.':
      '帖子和评论将从论坛移除，公开的 Git 历史记录中仍会保留这些内容。',
    'This post is no longer available.': '该帖子已被移除。',
    'This post changed. Check its status and try again.':
      '帖子已更新，请确认最新状态后重试。',
    'Original post not found.': '找不到原帖。',
    'Could not confirm the change. Refresh this post before trying again.':
      '无法确认操作结果，请刷新帖子后再试。',
    'No discussions yet': '还没有帖子',
    'Read forum': '浏览论坛',
    'New post': '发帖',
    Comment: '评论',
    'Remove like': '取消点赞',
    'Like this post': '点赞这篇帖子',
    'Posting as {{name}}': '发布身份：{{name}}',
    'Loading forum…': '正在加载论坛…',
    'Unable to load the forum.': '论坛暂时无法加载。',
    Retry: '重试',
    'Submitted. The forum updates after its next deployment.':
      '已提交。论坛页面将在下一次发布后更新。',
    'View submission': '查看提交内容',
    'Share post': '分享帖子',
    'Share comment': '分享评论',
    'View original commit': '查看原始提交',
    'Link copied': '链接已复制',
    'Copy this link': '复制此链接',
    'View commit': '查看提交记录',
    'Read post': '阅读帖子',
    Title: '标题',
    '{{count}} / 200 characters': '{{count}} / 200 字符',
    'Markdown text': 'Markdown 正文',
    'Posts and comments are public.': '帖子和评论会公开展示。',
    '{{count}} / 65,536 bytes': '{{count}} / 65,536 字节',
    'Enter a title of 1–200 characters.': '请输入 1–200 字符的标题。',
    'Enter Markdown text up to 64 KiB.':
      '请输入不超过 64 KiB 的 Markdown 正文。',
    'Try again in {{seconds}} seconds.': '请在 {{seconds}} 秒后重试。',
    'Submitting…': '正在提交…',
    'Retry submission': '重试此次提交',
    'Submit post': '提交帖子',
    'Submit comment': '提交评论',
    Unlike: '取消点赞',
    Like: '点赞',
    'Write another post': '再写一篇帖子',
    'Write another comment': '再写一条评论',
    'Invalid forum link.': '论坛链接无效。',
    'Sign in again to continue.': '请重新登录后继续。',
    'This submission conflicts with an existing record. Your draft has been kept.':
      '此次提交与已有记录冲突，草稿已保留。',
    'Please wait before submitting again.': '请稍候再提交。',
    'The submission was rejected. Check the title and text before retrying.':
      '提交被拒绝，请检查标题和正文后重试。',
    'The result is uncertain. Retry the same submission to check it.':
      '提交结果待核对。请重试同一次提交以确认结果。',
  },
  'zh-TW': {
    'Choose a post that is not marked as a duplicate.':
      '請選擇未標記為重複的原文。',
    'You do not have permission to manage this post.':
      '你沒有管理此貼文的權限。',
    'Open discussion': '進行中',
    'Completed discussion': '已完成',
    'Duplicate discussion': '重複',
    'Closed discussion': '已關閉',
    'Manage post': '管理貼文',
    'Close as completed': '標記為已完成並關閉',
    'Close as duplicate': '標記為重複並關閉',
    'Close post': '關閉貼文',
    'Reopen post': '重新開啟',
    'Delete post': '刪除貼文',
    'View original post': '查看原文',
    'Original post link or ID (optional)': '原文連結或 ID（選填）',
    'Enter a link or ID for another post in this forum.':
      '請輸入本論壇其他貼文的連結或 ID。',
    'This removes the post and its comments from the forum. They remain in public Git history.':
      '貼文及留言將從論壇移除，公開的 Git 歷史紀錄仍會保留這些內容。',
    'This post is no longer available.': '此貼文已移除。',
    'This post changed. Check its status and try again.':
      '貼文已更新，請確認最新狀態後重試。',
    'Original post not found.': '找不到原文。',
    'Could not confirm the change. Refresh this post before trying again.':
      '無法確認操作結果，請重新整理貼文後再試。',
    'No discussions yet': '還沒有貼文',
    'Read forum': '瀏覽論壇',
    'New post': '發文',
    Comment: '留言',
    'Remove like': '取消按讚',
    'Like this post': '為這篇貼文按讚',
    'Posting as {{name}}': '發布身分：{{name}}',
    'Loading forum…': '正在載入論壇…',
    'Unable to load the forum.': '暫時無法載入論壇。',
    Retry: '重試',
    'Submitted. The forum updates after its next deployment.':
      '已提交。論壇頁面將在下次發布後更新。',
    'View submission': '查看提交內容',
    'Share post': '分享貼文',
    'Share comment': '分享留言',
    'View original commit': '查看原始提交',
    'Link copied': '已複製連結',
    'Copy this link': '複製此連結',
    'View commit': '查看提交記錄',
    'Read post': '閱讀貼文',
    Title: '標題',
    '{{count}} / 200 characters': '{{count}} / 200 字元',
    'Markdown text': 'Markdown 內文',
    'Posts and comments are public.': '貼文和留言會公開顯示。',
    '{{count}} / 65,536 bytes': '{{count}} / 65,536 位元組',
    'Enter a title of 1–200 characters.': '請輸入 1–200 字元的標題。',
    'Enter Markdown text up to 64 KiB.':
      '請輸入不超過 64 KiB 的 Markdown 內文。',
    'Try again in {{seconds}} seconds.': '請在 {{seconds}} 秒後重試。',
    'Submitting…': '正在提交…',
    'Retry submission': '重試此次提交',
    'Submit post': '提交貼文',
    'Submit comment': '提交留言',
    Unlike: '取消按讚',
    Like: '按讚',
    'Write another post': '再寫一篇貼文',
    'Write another comment': '再寫一則留言',
    'Invalid forum link.': '論壇連結無效。',
    'Sign in again to continue.': '請重新登入後繼續。',
    'This submission conflicts with an existing record. Your draft has been kept.':
      '此次提交與既有記錄衝突，草稿已保留。',
    'Please wait before submitting again.': '請稍候再提交。',
    'The submission was rejected. Check the title and text before retrying.':
      '提交遭拒，請檢查標題和內文後重試。',
    'The result is uncertain. Retry the same submission to check it.':
      '提交結果待確認。請重試同一次提交以確認結果。',
  },
  fr: {
    'Choose a post that is not marked as a duplicate.':
      'Choisissez une publication qui n’est pas marquée comme doublon.',
    'You do not have permission to manage this post.':
      'Vous n’avez pas l’autorisation de gérer cette publication.',
    'Open discussion': 'Ouverte',
    'Completed discussion': 'Terminée',
    'Duplicate discussion': 'Doublon',
    'Closed discussion': 'Fermée',
    'Manage post': 'Gérer la publication',
    'Close as completed': 'Clore comme terminée',
    'Close as duplicate': 'Clore comme doublon',
    'Close post': 'Clore la publication',
    'Reopen post': 'Rouvrir la publication',
    'Delete post': 'Supprimer la publication',
    'View original post': 'Voir la publication d’origine',
    'Original post link or ID (optional)':
      'Lien ou ID de la publication d’origine (facultatif)',
    'Enter a link or ID for another post in this forum.':
      'Saisissez le lien ou l’ID d’une autre publication de ce forum.',
    'This removes the post and its comments from the forum. They remain in public Git history.':
      'La publication et ses commentaires disparaîtront du forum. Ils resteront dans l’historique Git public.',
    'This post is no longer available.':
      'Cette publication n’est plus disponible.',
    'This post changed. Check its status and try again.':
      'La publication a changé. Vérifiez son statut et réessayez.',
    'Original post not found.': 'Publication d’origine introuvable.',
    'Could not confirm the change. Refresh this post before trying again.':
      'Modification non confirmée. Actualisez la publication avant de réessayer.',
    'No discussions yet': 'Aucune discussion pour le moment',
    'Read forum': 'Lire le forum',
    'New post': 'Nouvelle publication',
    Comment: 'Commentaire',
    'Remove like': 'Retirer la mention J’aime',
    'Like this post': 'Aimer cette publication',
    'Posting as {{name}}': 'Publication en tant que {{name}}',
    'Loading forum…': 'Chargement du forum…',
    'Unable to load the forum.': 'Impossible de charger le forum.',
    Retry: 'Réessayer',
    'Submitted. The forum updates after its next deployment.':
      'Envoi enregistré. Le forum sera mis à jour lors de sa prochaine publication.',
    'View submission': 'Voir le contenu envoyé',
    'Share post': 'Partager la publication',
    'Share comment': 'Partager le commentaire',
    'View original commit': 'Voir le commit initial',
    'Link copied': 'Lien copié',
    'Copy this link': 'Copier ce lien',
    'View commit': 'Voir le commit',
    'Read post': 'Lire la publication',
    Title: 'Titre',
    '{{count}} / 200 characters': '{{count}} / 200 caractères',
    'Markdown text': 'Texte Markdown',
    'Posts and comments are public.':
      'Les publications et les commentaires sont publics.',
    '{{count}} / 65,536 bytes': '{{count}} / 65,536 octets',
    'Enter a title of 1–200 characters.':
      'Saisissez un titre de 1 à 200 caractères.',
    'Enter Markdown text up to 64 KiB.':
      'Saisissez un texte Markdown de 64 Kio maximum.',
    'Try again in {{seconds}} seconds.': 'Réessayez dans {{seconds}} secondes.',
    'Submitting…': 'Envoi en cours…',
    'Retry submission': 'Réessayer cet envoi',
    'Submit post': 'Envoyer la publication',
    'Submit comment': 'Envoyer le commentaire',
    Unlike: 'Ne plus aimer',
    Like: 'J’aime',
    'Write another post': 'Écrire une autre publication',
    'Write another comment': 'Écrire un autre commentaire',
    'Invalid forum link.': 'Lien du forum non valide.',
    'Sign in again to continue.': 'Reconnectez-vous pour continuer.',
    'This submission conflicts with an existing record. Your draft has been kept.':
      'Cet envoi est en conflit avec un enregistrement existant. Votre brouillon est conservé.',
    'Please wait before submitting again.':
      'Veuillez patienter avant un nouvel envoi.',
    'The submission was rejected. Check the title and text before retrying.':
      'L’envoi a été refusé. Vérifiez le titre et le texte avant de réessayer.',
    'The result is uncertain. Retry the same submission to check it.':
      'Le résultat reste à confirmer. Réessayez le même envoi pour le vérifier.',
  },
  ru: {
    'Choose a post that is not marked as a duplicate.':
      'Выберите публикацию, которая не отмечена как дубликат.',
    'You do not have permission to manage this post.':
      'У вас нет прав на управление этой публикацией.',
    'Open discussion': 'Открыто',
    'Completed discussion': 'Завершено',
    'Duplicate discussion': 'Дубликат',
    'Closed discussion': 'Закрыто',
    'Manage post': 'Управление публикацией',
    'Close as completed': 'Закрыть как выполненное',
    'Close as duplicate': 'Закрыть как дубликат',
    'Close post': 'Закрыть публикацию',
    'Reopen post': 'Открыть снова',
    'Delete post': 'Удалить публикацию',
    'View original post': 'Открыть исходную публикацию',
    'Original post link or ID (optional)':
      'Ссылка или ID исходной публикации (необязательно)',
    'Enter a link or ID for another post in this forum.':
      'Укажите ссылку или ID другой публикации на этом форуме.',
    'This removes the post and its comments from the forum. They remain in public Git history.':
      'Публикация и комментарии исчезнут с форума, но сохранятся в открытой истории Git.',
    'This post is no longer available.': 'Эта публикация больше недоступна.',
    'This post changed. Check its status and try again.':
      'Публикация изменилась. Проверьте её статус и повторите попытку.',
    'Original post not found.': 'Исходная публикация не найдена.',
    'Could not confirm the change. Refresh this post before trying again.':
      'Не удалось подтвердить изменение. Обновите публикацию и повторите попытку.',
    'No discussions yet': 'Обсуждений пока нет',
    'Read forum': 'Открыть форум',
    'New post': 'Новая публикация',
    Comment: 'Комментарий',
    'Remove like': 'Убрать отметку «Нравится»',
    'Like this post': 'Отметить публикацию',
    'Posting as {{name}}': 'Публикация от имени {{name}}',
    'Loading forum…': 'Загрузка форума…',
    'Unable to load the forum.': 'Не удалось загрузить форум.',
    Retry: 'Повторить',
    'Submitted. The forum updates after its next deployment.':
      'Отправка сохранена. Форум обновится после следующей публикации сайта.',
    'View submission': 'Посмотреть отправленный текст',
    'Share post': 'Поделиться публикацией',
    'Share comment': 'Поделиться комментарием',
    'View original commit': 'Открыть исходный коммит',
    'Link copied': 'Ссылка скопирована',
    'Copy this link': 'Скопируйте ссылку',
    'View commit': 'Посмотреть коммит',
    'Read post': 'Прочитать публикацию',
    Title: 'Заголовок',
    '{{count}} / 200 characters': '{{count}} / 200 символов',
    'Markdown text': 'Текст Markdown',
    'Posts and comments are public.': 'Публикации и комментарии общедоступны.',
    '{{count}} / 65,536 bytes': '{{count}} / 65,536 байт',
    'Enter a title of 1–200 characters.':
      'Введите заголовок длиной от 1 до 200 символов.',
    'Enter Markdown text up to 64 KiB.':
      'Введите текст Markdown размером до 64 КиБ.',
    'Try again in {{seconds}} seconds.': 'Повторите через {{seconds}} секунд.',
    'Submitting…': 'Отправка…',
    'Retry submission': 'Повторить эту отправку',
    'Submit post': 'Отправить публикацию',
    'Submit comment': 'Отправить комментарий',
    Unlike: 'Убрать отметку',
    Like: 'Нравится',
    'Write another post': 'Написать ещё публикацию',
    'Write another comment': 'Написать ещё комментарий',
    'Invalid forum link.': 'Недействительная ссылка на форум.',
    'Sign in again to continue.': 'Войдите снова, чтобы продолжить.',
    'This submission conflicts with an existing record. Your draft has been kept.':
      'Эта отправка конфликтует с существующей записью. Черновик сохранён.',
    'Please wait before submitting again.':
      'Подождите перед повторной отправкой.',
    'The submission was rejected. Check the title and text before retrying.':
      'Отправка отклонена. Проверьте заголовок и текст и повторите попытку.',
    'The result is uncertain. Retry the same submission to check it.':
      'Результат требует проверки. Повторите ту же отправку, чтобы уточнить его.',
  },
  ja: {
    'Choose a post that is not marked as a duplicate.':
      '重複としてマークされていない投稿を選択してください。',
    'You do not have permission to manage this post.':
      'この投稿を管理する権限がありません。',
    'Open discussion': '対応中',
    'Completed discussion': '完了',
    'Duplicate discussion': '重複',
    'Closed discussion': 'クローズ済み',
    'Manage post': '投稿を管理',
    'Close as completed': '完了として閉じる',
    'Close as duplicate': '重複として閉じる',
    'Close post': '投稿を閉じる',
    'Reopen post': '投稿を再開',
    'Delete post': '投稿を削除',
    'View original post': '元の投稿を表示',
    'Original post link or ID (optional)': '元の投稿のリンクまたは ID（任意）',
    'Enter a link or ID for another post in this forum.':
      'このフォーラムにある別の投稿のリンクまたは ID を入力してください。',
    'This removes the post and its comments from the forum. They remain in public Git history.':
      '投稿とコメントはフォーラムから削除されます。公開の Git 履歴には残ります。',
    'This post is no longer available.': 'この投稿は表示できません。',
    'This post changed. Check its status and try again.':
      '投稿が更新されました。状態を確認してからやり直してください。',
    'Original post not found.': '元の投稿が見つかりません。',
    'Could not confirm the change. Refresh this post before trying again.':
      '変更を確認できませんでした。投稿を再読み込みしてからやり直してください。',
    'No discussions yet': 'まだ投稿がありません',
    'Read forum': 'フォーラムを読む',
    'New post': '新しい投稿',
    Comment: 'コメント',
    'Remove like': 'いいねを取り消す',
    'Like this post': 'この投稿にいいね',
    'Posting as {{name}}': '投稿者：{{name}}',
    'Loading forum…': 'フォーラムを読み込み中…',
    'Unable to load the forum.': 'フォーラムを読み込めません。',
    Retry: '再試行',
    'Submitted. The forum updates after its next deployment.':
      '送信しました。フォーラムは次回の公開時に更新されます。',
    'View submission': '送信内容を見る',
    'Share post': '投稿を共有',
    'Share comment': 'コメントを共有',
    'View original commit': '元のコミットを表示',
    'Link copied': 'リンクをコピーしました',
    'Copy this link': 'このリンクをコピー',
    'View commit': 'コミットを見る',
    'Read post': '投稿を読む',
    Title: 'タイトル',
    '{{count}} / 200 characters': '{{count}} / 200 文字',
    'Markdown text': 'Markdown 本文',
    'Posts and comments are public.': '投稿とコメントは公開されます。',
    '{{count}} / 65,536 bytes': '{{count}} / 65,536 バイト',
    'Enter a title of 1–200 characters.':
      '1〜200 文字のタイトルを入力してください。',
    'Enter Markdown text up to 64 KiB.':
      '64 KiB 以下の Markdown 本文を入力してください。',
    'Try again in {{seconds}} seconds.':
      '{{seconds}} 秒後に再試行してください。',
    'Submitting…': '送信中…',
    'Retry submission': 'この送信を再試行',
    'Submit post': '投稿を送信',
    'Submit comment': 'コメントを送信',
    Unlike: 'いいねを取り消す',
    Like: 'いいね',
    'Write another post': '別の投稿を書く',
    'Write another comment': '別のコメントを書く',
    'Invalid forum link.': 'フォーラムのリンクが無効です。',
    'Sign in again to continue.': '再ログインして続けてください。',
    'This submission conflicts with an existing record. Your draft has been kept.':
      '既存の記録と競合しています。下書きは保持されています。',
    'Please wait before submitting again.':
      'しばらく待ってから再送信してください。',
    'The submission was rejected. Check the title and text before retrying.':
      '送信が拒否されました。タイトルと本文を確認して再試行してください。',
    'The result is uncertain. Retry the same submission to check it.':
      '送信結果は確認待ちです。同じ内容を再送信して結果を確認してください。',
  },
  vi: {
    'Choose a post that is not marked as a duplicate.':
      'Chọn bài viết chưa được đánh dấu là trùng lặp.',
    'You do not have permission to manage this post.':
      'Bạn không có quyền quản lý bài viết này.',
    'Open discussion': 'Đang mở',
    'Completed discussion': 'Đã hoàn thành',
    'Duplicate discussion': 'Trùng lặp',
    'Closed discussion': 'Đã đóng',
    'Manage post': 'Quản lý bài viết',
    'Close as completed': 'Đóng vì đã hoàn thành',
    'Close as duplicate': 'Đóng vì trùng lặp',
    'Close post': 'Đóng bài viết',
    'Reopen post': 'Mở lại bài viết',
    'Delete post': 'Xóa bài viết',
    'View original post': 'Xem bài viết gốc',
    'Original post link or ID (optional)':
      'Liên kết hoặc ID bài viết gốc (không bắt buộc)',
    'Enter a link or ID for another post in this forum.':
      'Nhập liên kết hoặc ID của bài viết khác trong diễn đàn này.',
    'This removes the post and its comments from the forum. They remain in public Git history.':
      'Bài viết và bình luận sẽ bị gỡ khỏi diễn đàn. Nội dung vẫn còn trong lịch sử Git công khai.',
    'This post is no longer available.': 'Bài viết này không còn khả dụng.',
    'This post changed. Check its status and try again.':
      'Bài viết đã thay đổi. Kiểm tra trạng thái rồi thử lại.',
    'Original post not found.': 'Không tìm thấy bài viết gốc.',
    'Could not confirm the change. Refresh this post before trying again.':
      'Chưa thể xác nhận thay đổi. Hãy tải lại bài viết trước khi thử lại.',
    'No discussions yet': 'Chưa có thảo luận',
    'Read forum': 'Đọc diễn đàn',
    'New post': 'Bài viết mới',
    Comment: 'Bình luận',
    'Remove like': 'Bỏ thích',
    'Like this post': 'Thích bài viết này',
    'Posting as {{name}}': 'Đăng với tên {{name}}',
    'Loading forum…': 'Đang tải diễn đàn…',
    'Unable to load the forum.': 'Không thể tải diễn đàn.',
    Retry: 'Thử lại',
    'Submitted. The forum updates after its next deployment.':
      'Đã ghi nhận. Diễn đàn sẽ cập nhật ở lần xuất bản tiếp theo.',
    'View submission': 'Xem nội dung đã gửi',
    'Share post': 'Chia sẻ bài viết',
    'Share comment': 'Chia sẻ bình luận',
    'View original commit': 'Xem commit gốc',
    'Link copied': 'Đã sao chép liên kết',
    'Copy this link': 'Sao chép liên kết này',
    'View commit': 'Xem commit',
    'Read post': 'Đọc bài viết',
    Title: 'Tiêu đề',
    '{{count}} / 200 characters': '{{count}} / 200 ký tự',
    'Markdown text': 'Nội dung Markdown',
    'Posts and comments are public.':
      'Bài viết và bình luận được hiển thị công khai.',
    '{{count}} / 65,536 bytes': '{{count}} / 65,536 byte',
    'Enter a title of 1–200 characters.': 'Nhập tiêu đề từ 1 đến 200 ký tự.',
    'Enter Markdown text up to 64 KiB.':
      'Nhập nội dung Markdown không quá 64 KiB.',
    'Try again in {{seconds}} seconds.': 'Thử lại sau {{seconds}} giây.',
    'Submitting…': 'Đang gửi…',
    'Retry submission': 'Thử lại lần gửi này',
    'Submit post': 'Gửi bài viết',
    'Submit comment': 'Gửi bình luận',
    Unlike: 'Bỏ thích',
    Like: 'Thích',
    'Write another post': 'Viết bài khác',
    'Write another comment': 'Viết bình luận khác',
    'Invalid forum link.': 'Liên kết diễn đàn không hợp lệ.',
    'Sign in again to continue.': 'Đăng nhập lại để tiếp tục.',
    'This submission conflicts with an existing record. Your draft has been kept.':
      'Lần gửi này xung đột với bản ghi hiện có. Bản nháp đã được giữ lại.',
    'Please wait before submitting again.': 'Vui lòng đợi trước khi gửi lại.',
    'The submission was rejected. Check the title and text before retrying.':
      'Lần gửi bị từ chối. Kiểm tra tiêu đề và nội dung trước khi thử lại.',
    'The result is uncertain. Retry the same submission to check it.':
      'Kết quả cần được xác minh. Gửi lại đúng nội dung này để kiểm tra kết quả.',
  },
} as const

const registered = new WeakSet<I18nInstance>()

export function registerGitForumTranslations(instance: I18nInstance = i18next) {
  if (registered.has(instance)) return
  for (const [language, translations] of Object.entries(gitForumTranslations)) {
    instance.addResourceBundle(
      language,
      'translation',
      translations,
      true,
      true
    )
  }
  registered.add(instance)
}
